//! Main-thread macOS ownership for native Preview surfaces.
//!
//! Wry's WebView is intentionally neither `Send` nor `Sync`. Application and
//! workspace controllers exchange only the platform-neutral projections and
//! events from `preview`; native WebKit objects never leave this module.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures::SinkExt;
use iced::Subscription;
use iced::window;
use iced::window::raw_window_handle::{
    AppKitWindowHandle, HandleError, HasWindowHandle, RawWindowHandle, WindowHandle,
};
use objc2_06::MainThreadMarker;
use objc2_06::rc::Retained;
use objc2_06::runtime::{AnyObject, Sel};
use objc2_app_kit_06::{
    NSAutoresizingMaskOptions, NSBitmapImageFileType, NSBitmapImageRep,
    NSBitmapImageRepPropertyKey, NSColor, NSImage, NSRunningApplication, NSView,
    NSViewLayerContentsRedrawPolicy, NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation_06::{
    NSArray, NSDate, NSDictionary, NSError, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_quartz_core_06::{CACornerMask, CALayer, CATransaction};
use objc2_web_kit_06::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{
    NewWindowResponse, PageLoadEvent, PermissionResponse, Rect, WebView, WebViewBuilder,
    WebViewBuilderExtDarwin, WebViewBuilderExtMacos, WebViewExtMacOS,
};

use crate::preview::{
    PreviewExternalTarget, PreviewGeneration, PreviewNativeCommand, PreviewNativeEvent,
    PreviewPresentationAction, PreviewSnapshotEpoch, PreviewSurfaceBounds, PreviewSurfaceColor,
    PreviewSurfacePresentation, PreviewSurfaceProjection, PreviewSurfaceSize, PreviewViewId,
    native_navigation_allowed, preview_occlusion_commit_matches, preview_presentation_action,
    preview_resize_exposure, preview_snapshot_matches,
};

pub fn open_external_target(target: &PreviewExternalTarget) -> Result<(), String> {
    MainThreadMarker::new().ok_or_else(|| {
        "Opening a Preview externally must be requested on the macOS main thread".to_owned()
    })?;
    let workspace = NSWorkspace::sharedWorkspace();

    match target {
        PreviewExternalTarget::Url(url) => {
            let url = NSURL::URLWithString(&NSString::from_str(url))
                .ok_or_else(|| "The Preview URL is invalid".to_owned())?;
            workspace
                .openURL(&url)
                .then_some(())
                .ok_or_else(|| "macOS could not open the Preview URL".to_owned())
        }
        PreviewExternalTarget::File(path) => {
            let path = path
                .to_str()
                .ok_or_else(|| "The Preview file path is not valid Unicode".to_owned())?;
            let file_url = NSURL::fileURLWithPath(&NSString::from_str(path));
            if target.opens_in_default_browser() {
                let probe = NSURL::URLWithString(&NSString::from_str("https://example.com"))
                    .expect("static HTTPS URL must be valid");
                let browser = workspace
                    .URLForApplicationToOpenURL(&probe)
                    .ok_or_else(|| "macOS has no default web browser".to_owned())?;
                let urls = NSArray::from_retained_slice(&[file_url]);
                let configuration = NSWorkspaceOpenConfiguration::configuration();
                configuration.setActivates(true);
                configuration.setPromptsUserIfNeeded(true);
                let handler = block2_06::RcBlock::new(
                    move |application: *mut NSRunningApplication, error: *mut NSError| {
                        let result = if let Some(error) = unsafe { error.as_ref() } {
                            Err(format!(
                                "macOS could not open the Preview file: {}",
                                error.localizedDescription()
                            ))
                        } else if application.is_null() {
                            Err("macOS did not launch the default web browser".to_owned())
                        } else {
                            Ok(())
                        };
                        let _ = preview_event_channel()
                            .0
                            .try_send(PreviewNativeEvent::ExternalOpenCompleted(result));
                    },
                );
                workspace.openURLs_withApplicationAtURL_configuration_completionHandler(
                    &urls,
                    &browser,
                    &configuration,
                    Some(&handler),
                );
                Ok(())
            } else {
                workspace
                    .openURL(&file_url)
                    .then_some(())
                    .ok_or_else(|| "macOS could not open the Preview file".to_owned())
            }
        }
    }
}

static PREVIEW_EVENT_CHANNEL: OnceLock<(
    crossbeam_channel::Sender<PreviewNativeEvent>,
    crossbeam_channel::Receiver<PreviewNativeEvent>,
)> = OnceLock::new();

static SNAPSHOT_SETTLE_CHANNEL: OnceLock<(
    crossbeam_channel::Sender<()>,
    crossbeam_channel::Receiver<()>,
)> = OnceLock::new();

const PREVIEW_DIAGNOSTICS_ENV: &str = "ULTRA_TERMINAL_PREVIEW_DIAGNOSTICS";
static PREVIEW_DIAGNOSTICS: OnceLock<Option<Mutex<BufWriter<File>>>> = OnceLock::new();
static PREVIEW_DIAGNOSTIC_ORIGIN: OnceLock<Instant> = OnceLock::new();
static PREVIEW_DIAGNOSTIC_SEQUENCE: AtomicU64 = AtomicU64::new(1);

struct NativePreviewSurface {
    host: Retained<NSView>,
    webview: WebView,
    resize_right_cover: Retained<CALayer>,
    resize_bottom_cover: Retained<CALayer>,
    presented_content_size: PreviewSurfaceSize,
    page_canvas_background: Option<PreviewSurfaceColor>,
    generation: Rc<Cell<PreviewGeneration>>,
    expected_url: Rc<RefCell<String>>,
    read_root: Rc<RefCell<Option<PathBuf>>>,
    projection: PreviewSurfaceProjection,
    host_is_visible: bool,
    has_presented_live_frame: bool,
    published_snapshot: Option<(
        PreviewGeneration,
        PreviewSurfaceBounds,
        PreviewSnapshotEpoch,
    )>,
    geometry_dirty: bool,
    snapshot_in_flight: Option<PreviewSnapshotEpoch>,
    snapshot_request_epoch: PreviewSnapshotEpoch,
    snapshot_published_epoch: PreviewSnapshotEpoch,
    snapshot_requested_bounds: Option<PreviewSurfaceBounds>,
    snapshot_failures: u8,
    diagnostic_last_viewport_request: Option<Instant>,
}

impl Drop for NativePreviewSurface {
    fn drop(&mut self) {
        self.host.removeFromSuperview();
    }
}

thread_local! {
    static PREVIEW_SURFACES: RefCell<HashMap<PreviewViewId, NativePreviewSurface>> =
        RefCell::new(HashMap::new());
    static PREVIEW_PARENT: Cell<Option<ParentHandle>> = const { Cell::new(None) };
}

fn preview_diagnostics_writer() -> Option<&'static Mutex<BufWriter<File>>> {
    PREVIEW_DIAGNOSTICS
        .get_or_init(|| {
            let path = std::env::var_os(PREVIEW_DIAGNOSTICS_ENV)?;
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(PathBuf::from(path))
                .ok()?;
            Some(Mutex::new(BufWriter::new(file)))
        })
        .as_ref()
}

fn preview_diagnostics_enabled() -> bool {
    preview_diagnostics_writer().is_some()
}

fn write_preview_diagnostic(event: &str, fields: serde_json::Value) {
    let Some(writer) = preview_diagnostics_writer() else {
        return;
    };
    let origin = PREVIEW_DIAGNOSTIC_ORIGIN.get_or_init(Instant::now);
    let record = serde_json::json!({
        "sequence": PREVIEW_DIAGNOSTIC_SEQUENCE.fetch_add(1, Ordering::Relaxed),
        "elapsed_micros": origin.elapsed().as_micros(),
        "pid": std::process::id(),
        "event": event,
        "fields": fields,
    });
    let Ok(mut writer) = writer.lock() else {
        return;
    };
    if serde_json::to_writer(&mut *writer, &record).is_ok() {
        let _ = writer.write_all(b"\n");
        let _ = writer.flush();
    }
}

fn diagnostic_rect(rect: NSRect) -> serde_json::Value {
    serde_json::json!({
        "x": rect.origin.x,
        "y": rect.origin.y,
        "width": rect.size.width,
        "height": rect.size.height,
    })
}

fn diagnostic_bounds(bounds: PreviewSurfaceBounds) -> serde_json::Value {
    serde_json::json!({
        "x": bounds.x,
        "y": bounds.y,
        "width": bounds.width,
        "height": bounds.height,
    })
}

fn diagnostic_view_hierarchy(view: &NSView, depth: u8) -> serde_json::Value {
    let children = if depth == 0 {
        Vec::new()
    } else {
        view.subviews()
            .iter()
            .take(16)
            .map(|child| diagnostic_view_hierarchy(&child, depth - 1))
            .collect::<Vec<_>>()
    };
    serde_json::json!({
        "class": view.class().name().to_string_lossy(),
        "frame": diagnostic_rect(view.frame()),
        "bounds": diagnostic_rect(view.bounds()),
        "hidden": view.isHidden(),
        "in_live_resize": view.inLiveResize(),
        "children": children,
    })
}

fn record_surface_geometry(
    surface: &NativePreviewSurface,
    event: &str,
    requested: PreviewSurfaceBounds,
) {
    if !preview_diagnostics_enabled() {
        return;
    }
    let webview = surface.webview.webview();
    write_preview_diagnostic(
        event,
        serde_json::json!({
            "preview_id": surface.projection.id.0,
            "generation": surface.generation.get().0,
            "requested": diagnostic_bounds(requested),
            "host_frame": diagnostic_rect(surface.host.frame()),
            "host_bounds": diagnostic_rect(surface.host.bounds()),
            "webview_frame": diagnostic_rect(webview.frame()),
            "webview_bounds": diagnostic_rect(webview.bounds()),
            "right_cover_frame": diagnostic_rect(surface.resize_right_cover.frame()),
            "right_cover_hidden": surface.resize_right_cover.isHidden(),
            "right_cover_z": surface.resize_right_cover.zPosition(),
            "bottom_cover_frame": diagnostic_rect(surface.resize_bottom_cover.frame()),
            "bottom_cover_hidden": surface.resize_bottom_cover.isHidden(),
            "bottom_cover_z": surface.resize_bottom_cover.zPosition(),
            "presented_content_width": surface.presented_content_size.width,
            "presented_content_height": surface.presented_content_size.height,
            "host_visible": surface.host_is_visible,
            "presentation": format!("{:?}", surface.projection.presentation),
            "in_live_resize": surface.host.inLiveResize(),
        }),
    );
}

fn record_surface_hierarchy(surface: &NativePreviewSurface, event: &str) {
    if !preview_diagnostics_enabled() {
        return;
    }
    write_preview_diagnostic(
        event,
        serde_json::json!({
            "preview_id": surface.projection.id.0,
            "generation": surface.generation.get().0,
            "host": diagnostic_view_hierarchy(&surface.host, 6),
        }),
    );
}

fn request_viewport_diagnostic(
    surface: &mut NativePreviewSurface,
    event: &'static str,
    requested: PreviewSurfaceBounds,
) {
    if !preview_diagnostics_enabled() {
        return;
    }
    let now = Instant::now();
    if surface
        .diagnostic_last_viewport_request
        .is_some_and(|last| now.duration_since(last) < Duration::from_millis(40))
    {
        return;
    }
    surface.diagnostic_last_viewport_request = Some(now);
    let id = surface.projection.id.0;
    let generation = surface.generation.get().0;
    let script = r#"(() => {
        const root = document.documentElement;
        const body = document.body;
        const viewport = window.visualViewport;
        const style = root ? getComputedStyle(root) : null;
        return {
            inner_width: window.innerWidth,
            inner_height: window.innerHeight,
            visual_width: viewport ? viewport.width : null,
            visual_height: viewport ? viewport.height : null,
            visual_offset_left: viewport ? viewport.offsetLeft : null,
            visual_offset_top: viewport ? viewport.offsetTop : null,
            root_client_width: root ? root.clientWidth : null,
            root_client_height: root ? root.clientHeight : null,
            root_scroll_width: root ? root.scrollWidth : null,
            root_scroll_height: root ? root.scrollHeight : null,
            body_client_width: body ? body.clientWidth : null,
            body_client_height: body ? body.clientHeight : null,
            overflow_x: style ? style.overflowX : null,
            overflow_y: style ? style.overflowY : null,
            scroll_x: window.scrollX,
            scroll_y: window.scrollY,
            device_pixel_ratio: window.devicePixelRatio
        };
    })()"#;
    if let Err(error) = surface
        .webview
        .evaluate_script_with_callback(script, move |result| {
            let viewport = serde_json::from_str::<serde_json::Value>(&result)
                .unwrap_or_else(|_| serde_json::json!({ "invalid_result": true }));
            write_preview_diagnostic(
                "dom_viewport",
                serde_json::json!({
                    "trigger": event,
                    "preview_id": id,
                    "generation": generation,
                    "requested": diagnostic_bounds(requested),
                    "viewport": viewport,
                }),
            );
        })
    {
        write_preview_diagnostic(
            "dom_viewport_request_failed",
            serde_json::json!({
                "trigger": event,
                "preview_id": id,
                "generation": generation,
                "error_kind": format!("{:?}", error),
            }),
        );
    }
}

const PAGE_CANVAS_COLOR_SCRIPT: &str = r#"(() => {
    const resolved = (element) => {
        if (!element) return null;
        const value = getComputedStyle(element).backgroundColor;
        const channels = value.match(/[\d.]+/g);
        if (!channels || channels.length < 3) return null;
        const alpha = channels.length > 3 ? Number(channels[3]) : 1;
        if (!Number.isFinite(alpha) || alpha <= 0) return null;
        return [
            Math.round(Number(channels[0])),
            Math.round(Number(channels[1])),
            Math.round(Number(channels[2])),
            Math.round(alpha * 255)
        ];
    };
    return resolved(document.documentElement) || resolved(document.body);
})()"#;

fn resolved_page_canvas_color(
    result: &str,
    fallback: PreviewSurfaceColor,
) -> Option<PreviewSurfaceColor> {
    let channels = serde_json::from_str::<Vec<u16>>(result).ok()?;
    let [red, green, blue, alpha] = channels.as_slice() else {
        return None;
    };
    let alpha = (*alpha).min(255) as u8;
    if alpha == 0 {
        return None;
    }
    let composite = |foreground: u16, background: u8| {
        let foreground = foreground.min(255) as u32;
        let alpha = u32::from(alpha);
        ((foreground * alpha + u32::from(background) * (255 - alpha) + 127) / 255) as u8
    };
    Some(PreviewSurfaceColor {
        red: composite(*red, fallback.red),
        green: composite(*green, fallback.green),
        blue: composite(*blue, fallback.blue),
        alpha: u8::MAX,
    })
}

fn apply_under_page_background(surface: &NativePreviewSurface, background: PreviewSurfaceColor) {
    let color = surface_color(background);
    // SAFETY: Ultra Terminal supports macOS 13+, where this public WebKit API
    // is available. This changes only WebKit's under-page and scrollbar-gutter
    // canvas; it neither injects CSS nor mutates the loaded document.
    unsafe {
        surface
            .webview
            .webview()
            .setUnderPageBackgroundColor(Some(&color));
    }
}

fn apply_page_edge_background(surface: &NativePreviewSurface, background: PreviewSurfaceColor) {
    apply_under_page_background(surface, background);
    apply_layer_background(&surface.resize_right_cover, background);
    apply_layer_background(&surface.resize_bottom_cover, background);
}

fn reset_page_canvas_background(id: PreviewViewId, generation: PreviewGeneration) {
    PREVIEW_SURFACES.with(|surfaces| {
        let mut surfaces = surfaces.borrow_mut();
        let Some(surface) = surfaces.get_mut(&id) else {
            return;
        };
        if surface.generation.get() != generation {
            return;
        }
        surface.page_canvas_background = None;
        apply_page_edge_background(surface, surface.projection.background);
    });
}

fn request_page_canvas_background(id: PreviewViewId, generation: PreviewGeneration) {
    let requested = PREVIEW_SURFACES.with(|surfaces| {
        let surfaces = surfaces.borrow();
        let Some(surface) = surfaces.get(&id) else {
            return false;
        };
        surface
            .webview
            .evaluate_script_with_callback(PAGE_CANVAS_COLOR_SCRIPT, move |result| {
                PREVIEW_SURFACES.with(|surfaces| {
                    let mut surfaces = surfaces.borrow_mut();
                    let Some(surface) = surfaces.get_mut(&id) else {
                        return;
                    };
                    if surface.generation.get() != generation {
                        return;
                    }
                    let fallback = surface.projection.background;
                    surface.page_canvas_background = resolved_page_canvas_color(&result, fallback);
                    apply_page_edge_background(
                        surface,
                        surface.page_canvas_background.unwrap_or(fallback),
                    );
                });
            })
            .is_ok()
    });
    if !requested {
        write_preview_diagnostic(
            "page_canvas_color_request_failed",
            serde_json::json!({
                "preview_id": id.0,
                "generation": generation.0,
            }),
        );
    }
}

#[derive(Clone, Copy)]
struct ParentHandle(RawWindowHandle);

impl ParentHandle {
    fn for_view(view: &NSView) -> Self {
        let view = NonNull::from(view).cast();
        Self(RawWindowHandle::AppKit(AppKitWindowHandle::new(view)))
    }

    fn view(self) -> Result<&'static NSView, String> {
        let RawWindowHandle::AppKit(handle) = self.0 else {
            return Err("Preview requires an AppKit parent view".to_owned());
        };
        // SAFETY: the raw handle is retained by Iced's live window. The bridge
        // stores it only for synchronous main-thread child-view operations.
        Ok(unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() })
    }
}

impl HasWindowHandle for ParentHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: `ParentHandle` is created only inside an Iced `window::run`
        // callback and is used synchronously while its AppKit NSView is live.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

pub fn preview_native_event_subscription() -> Subscription<PreviewNativeEvent> {
    Subscription::run(preview_native_event_stream)
}

fn preview_native_event_stream() -> impl futures::Stream<Item = PreviewNativeEvent> {
    let receiver = preview_event_channel().1.clone();
    iced::stream::channel(32, async move |mut output| {
        std::thread::spawn(move || {
            while let Ok(event) = receiver.recv() {
                if futures::executor::block_on(output.send(event)).is_err() {
                    break;
                }
            }
        });
        futures::future::pending::<()>().await;
    })
}

fn preview_event_channel() -> &'static (
    crossbeam_channel::Sender<PreviewNativeEvent>,
    crossbeam_channel::Receiver<PreviewNativeEvent>,
) {
    PREVIEW_EVENT_CHANNEL.get_or_init(crossbeam_channel::unbounded)
}

fn snapshot_settle_channel() -> &'static (
    crossbeam_channel::Sender<()>,
    crossbeam_channel::Receiver<()>,
) {
    SNAPSHOT_SETTLE_CHANNEL.get_or_init(|| {
        let channel = crossbeam_channel::bounded(1);
        let receiver = channel.1.clone();
        std::thread::spawn(move || {
            const SETTLE_DELAY: Duration = Duration::from_millis(90);
            while receiver.recv().is_ok() {
                loop {
                    match receiver.recv_timeout(SETTLE_DELAY) {
                        Ok(()) => continue,
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                            let _ = preview_event_channel()
                                .0
                                .try_send(PreviewNativeEvent::SnapshotSettleDue);
                            break;
                        }
                        Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        });
        channel
    })
}

fn signal_snapshot_settle() {
    let _ = snapshot_settle_channel().0.try_send(());
}

pub fn sync_preview_surfaces(
    iced_window: &dyn window::Window,
    projections: &[PreviewSurfaceProjection],
) -> Result<(), String> {
    let parent = ParentHandle(
        iced_window
            .window_handle()
            .map_err(|error| format!("could not access the Preview window handle: {error}"))?
            .as_raw(),
    );
    PREVIEW_PARENT.with(|stored| stored.set(Some(parent)));
    sync_preview_surfaces_with_parent(parent, projections)
}

/// Applies an update immediately when Iced is already running on AppKit's main
/// thread and the bridge has seen the window handle. This keeps native child
/// views on the same resize clock as the workbench instead of queueing an
/// unbounded series of `window::run` jobs during live resize.
pub fn try_sync_preview_surfaces(projections: &[PreviewSurfaceProjection]) -> Result<bool, String> {
    if MainThreadMarker::new().is_none() {
        return Ok(false);
    }
    let parent = PREVIEW_PARENT.with(Cell::get);
    let Some(parent) = parent else {
        return Ok(false);
    };
    sync_preview_surfaces_with_parent(parent, projections)?;
    Ok(true)
}

/// Applies only exact live-layout geometry to surfaces that already exist.
///
/// Surface creation, visibility, navigation, and removal remain controller
/// operations. This narrow path lets Iced's responsive composition be the sole
/// geometry clock during AppKit live resize without creating native objects
/// from a view pass.
pub fn try_sync_preview_surface_geometry(
    projections: &[PreviewSurfaceProjection],
) -> Result<(), String> {
    if MainThreadMarker::new().is_none() {
        return Ok(());
    }
    PREVIEW_SURFACES.with(|surfaces| -> Result<(), String> {
        let mut surfaces = surfaces.borrow_mut();
        for projection in projections {
            let Some(surface) = surfaces.get_mut(&projection.id) else {
                continue;
            };
            if surface.projection.corners != projection.corners {
                apply_host_corners(&surface.host, projection.corners);
                surface.projection.corners = projection.corners;
            }
            if surface.projection.bounds == projection.bounds {
                continue;
            }
            set_surface_frame(surface, projection.bounds)?;
            surface.projection.bounds = projection.bounds;
            surface.geometry_dirty = true;
            signal_snapshot_settle();
        }
        Ok(())
    })
}

fn sync_preview_surfaces_with_parent(
    parent: ParentHandle,
    projections: &[PreviewSurfaceProjection],
) -> Result<(), String> {
    let requested = projections
        .iter()
        .map(|projection| projection.id)
        .collect::<HashSet<_>>();

    PREVIEW_SURFACES.with(|surfaces| {
        surfaces.borrow_mut().retain(|id, _| requested.contains(id));
    });

    for projection in projections {
        let exists =
            PREVIEW_SURFACES.with(|surfaces| surfaces.borrow().contains_key(&projection.id));
        if !exists {
            let surface = build_surface(parent, projection.clone(), None)?;
            PREVIEW_SURFACES.with(|surfaces| {
                surfaces.borrow_mut().insert(projection.id, surface);
            });
            continue;
        }
        let mut request_snapshot = false;
        let mut require_fresh_snapshot = false;
        PREVIEW_SURFACES.with(|surfaces| -> Result<(), String> {
            let mut surfaces = surfaces.borrow_mut();
            let surface = surfaces
                .get_mut(&projection.id)
                .ok_or_else(|| "Preview surface disappeared during synchronization".to_owned())?;
            surface.generation.set(projection.generation);
            *surface.read_root.borrow_mut() = projection.read_root.clone();
            if surface.projection.corners != projection.corners {
                apply_host_corners(&surface.host, projection.corners);
            }
            if surface.projection.bounds != projection.bounds {
                set_surface_frame(surface, projection.bounds)?;
                surface.geometry_dirty = true;
                signal_snapshot_settle();
            }
            if surface.projection.background != projection.background {
                apply_surface_background(surface, projection.background)?;
            }
            if surface.projection.presentation != projection.presentation {
                if !projection.presentation.native_visible()
                    && preview_owns_first_responder(&surface.webview)
                {
                    surface
                        .webview
                        .focus_parent()
                        .map_err(|error| format!("could not return focus from Preview: {error}"))?;
                }
                let exact_snapshot =
                    surface
                        .published_snapshot
                        .is_some_and(|(generation, bounds, _)| {
                            generation == projection.generation && bounds == projection.bounds
                        });
                match preview_presentation_action(
                    projection.presentation,
                    surface.has_presented_live_frame,
                    exact_snapshot,
                ) {
                    PreviewPresentationAction::ShowLive => show_native_surface(surface),
                    PreviewPresentationAction::Hide => hide_native_surface(surface),
                    PreviewPresentationAction::PrepareExactSnapshot => {
                        request_snapshot = true;
                        require_fresh_snapshot |=
                            projection.presentation == PreviewSurfacePresentation::Occluded;
                    }
                }
            }
            if surface.projection.url != projection.url {
                *surface.expected_url.borrow_mut() = projection.url.clone();
                load_preview_url(
                    &surface.webview,
                    &projection.url,
                    projection.read_root.as_deref(),
                )?;
            }
            surface.projection = projection.clone();
            request_snapshot |= projection.presentation == PreviewSurfacePresentation::Live
                && !surface.has_presented_live_frame;
            Ok(())
        })?;
        if request_snapshot {
            schedule_surface_snapshot(projection.id, projection.generation, require_fresh_snapshot);
        }
    }
    Ok(())
}

fn hide_native_surface(surface: &mut NativePreviewSurface) {
    if !surface.host_is_visible {
        return;
    }
    surface.host.setHidden(true);
    surface.host_is_visible = false;
}

fn show_native_surface(surface: &mut NativePreviewSurface) {
    if surface.host_is_visible {
        return;
    }
    surface.host.setHidden(false);
    surface.host_is_visible = true;
    surface.has_presented_live_frame = true;
}

// The address bar occupies the top corners. Mask the host so the WebView
// and live-resize covers clip together without changing the CSS viewport.
fn host_corners(corners: crate::ui::primitives::CornerMask, flipped: bool) -> CACornerMask {
    let mut mask = CACornerMask::empty();
    if corners.bottom_left {
        mask |= if flipped {
            CACornerMask::LayerMinXMaxYCorner
        } else {
            CACornerMask::LayerMinXMinYCorner
        };
    }
    if corners.bottom_right {
        mask |= if flipped {
            CACornerMask::LayerMaxXMaxYCorner
        } else {
            CACornerMask::LayerMaxXMinYCorner
        };
    }
    mask
}

fn apply_host_corners(host: &NSView, corners: crate::ui::primitives::CornerMask) {
    let Some(layer) = host.layer() else { return };
    let mask = host_corners(corners, host.isFlipped());
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    layer.setMaskedCorners(mask);
    layer.setCornerRadius(if mask.is_empty() {
        0.0
    } else {
        f64::from(crate::ui::metrics::Metrics::WORKSPACE_RADIUS)
    });
    CATransaction::commit();
}

fn set_host_frame(host: &NSView, bounds: PreviewSurfaceBounds) -> Result<(), String> {
    // SAFETY: bridge-owned hosts remain attached to Iced's retained AppKit
    // content view for their complete lifetime.
    let parent = unsafe { host.superview() }
        .ok_or_else(|| "Preview host is no longer attached to its Iced window".to_owned())?;
    let frame = bounds.appkit_frame(parent.bounds().size.height, parent.isFlipped());
    // A direct setFrame call is synchronous and does not use the animator
    // proxy, so AppKit applies no implicit resize animation.
    host.setFrame(ns_rect(frame));
    // Force AppKit's autoresizing pass in the same main-thread turn. Without
    // this flush, WKWebView can retain its previous backing extent until a
    // later layout transaction and expose right or bottom backing strips.
    host.setNeedsLayout(true);
    host.layoutSubtreeIfNeeded();
    host.setNeedsDisplay(true);
    Ok(())
}

fn set_surface_frame(
    surface: &mut NativePreviewSurface,
    bounds: PreviewSurfaceBounds,
) -> Result<(), String> {
    record_surface_geometry(surface, "geometry_before", bounds);
    apply_resize_exposure(surface, bounds.logical_size());
    set_host_frame(&surface.host, bounds)?;
    let webview = surface.webview.webview();
    webview.setFrame(ns_rect(local_surface_bounds(bounds)));
    flush_webview_layout(&surface.webview);
    record_surface_geometry(surface, "geometry_after", bounds);
    request_viewport_diagnostic(surface, "geometry_after", bounds);
    Ok(())
}

fn apply_resize_exposure(surface: &NativePreviewSurface, current: PreviewSurfaceSize) {
    let exposure = preview_resize_exposure(surface.presented_content_size, current);
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    set_resize_cover(&surface.resize_right_cover, exposure.right);
    set_resize_cover(&surface.resize_bottom_cover, exposure.bottom);
    CATransaction::commit();
}

fn clear_resize_exposure(surface: &mut NativePreviewSurface, presented: PreviewSurfaceSize) {
    surface.presented_content_size = presented;
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    surface.resize_right_cover.setHidden(true);
    surface.resize_bottom_cover.setHidden(true);
    CATransaction::commit();
}

fn set_resize_cover(layer: &CALayer, bounds: Option<PreviewSurfaceBounds>) {
    let Some(bounds) = bounds else {
        layer.setHidden(true);
        return;
    };
    layer.setFrame(ns_rect(bounds));
    layer.setHidden(false);
    layer.setNeedsDisplay();
}

fn flush_webview_layout(webview: &WebView) {
    let view = webview.webview();
    view.setNeedsLayout(true);
    view.layoutSubtreeIfNeeded();
    view.setNeedsDisplay(true);
}

fn ns_rect(bounds: PreviewSurfaceBounds) -> NSRect {
    NSRect::new(
        NSPoint::new(bounds.x, bounds.y),
        NSSize::new(bounds.width.max(1.0), bounds.height.max(1.0)),
    )
}

fn local_surface_bounds(bounds: PreviewSurfaceBounds) -> PreviewSurfaceBounds {
    PreviewSurfaceBounds {
        x: 0.0,
        y: 0.0,
        width: bounds.width,
        height: bounds.height,
    }
}

fn surface_color(color: PreviewSurfaceColor) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(
        f64::from(color.red) / 255.0,
        f64::from(color.green) / 255.0,
        f64::from(color.blue) / 255.0,
        f64::from(color.alpha) / 255.0,
    )
}

fn apply_view_backing_background(view: &NSView, background: PreviewSurfaceColor) {
    view.setWantsLayer(true);
    let color = surface_color(background);
    // SAFETY: wantsLayer synchronously creates a CALayer owned by the view.
    // The NSColor retains its CGColor for the duration of this assignment.
    unsafe {
        let layer: *mut AnyObject = objc2_06::msg_send![view, layer];
        if !layer.is_null() {
            let cg_color: *mut AnyObject = objc2_06::msg_send![&*color, CGColor];
            let _: () = objc2_06::msg_send![layer, setBackgroundColor: cg_color];
            let _: () = objc2_06::msg_send![layer, setMasksToBounds: true];
        }
    }
}

fn apply_layer_background(layer: &CALayer, background: PreviewSurfaceColor) {
    let color = surface_color(background);
    let cg_color = color.CGColor();
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    layer.setBackgroundColor(Some(&cg_color));
    layer.setOpaque(background.alpha == u8::MAX);
    layer.setNeedsDisplay();
    CATransaction::commit();
}

fn apply_surface_background(
    surface: &mut NativePreviewSurface,
    background: PreviewSurfaceColor,
) -> Result<(), String> {
    apply_view_backing_background(&surface.host, background);
    let webview_view = surface.webview.webview();
    // Keep the public AppKit host aligned with the resolved pane color. Once
    // the document canvas is known, WebKit's under-page surface and the
    // transient topmost edge covers use that page color instead.
    apply_view_backing_background(&webview_view, background);
    apply_page_edge_background(
        surface,
        surface.page_canvas_background.unwrap_or(background),
    );
    Ok(())
}

fn preview_owns_first_responder(webview: &WebView) -> bool {
    let webview = webview.webview();
    // SAFETY: the WKWebView and its owning NSWindow are retained by the
    // main-thread bridge. AppKit's first responder is queried synchronously.
    unsafe {
        let webview: *mut AnyObject = Retained::as_ptr(&webview).cast_mut().cast();
        let window: *mut AnyObject = objc2_06::msg_send![webview, window];
        if window.is_null() {
            return false;
        }
        let responder: *mut AnyObject = objc2_06::msg_send![window, firstResponder];
        if responder.is_null() {
            return false;
        }
        let is_view: bool =
            objc2_06::msg_send![responder, respondsToSelector: objc2_06::sel!(isDescendantOf:)];
        is_view && objc2_06::msg_send![responder, isDescendantOf: webview]
    }
}

pub fn apply_preview_command(
    iced_window: &dyn window::Window,
    command: PreviewNativeCommand,
) -> Result<(), String> {
    match command {
        PreviewNativeCommand::RefreshSettledSnapshots => {
            schedule_settled_surface_snapshots();
            Ok(())
        }
        PreviewNativeCommand::CommitExactOcclusion {
            id,
            generation,
            size,
            epoch,
        } => PREVIEW_SURFACES.with(|surfaces| {
            let mut surfaces = surfaces.borrow_mut();
            let Some(surface) = surfaces.get_mut(&id) else {
                return Ok(());
            };
            if preview_occlusion_commit_matches(
                &surface.projection,
                surface.published_snapshot,
                generation,
                size,
                epoch,
            ) {
                hide_native_surface(surface);
            }
            Ok(())
        }),
        PreviewNativeCommand::ClearWebsiteData => {
            let result: Result<(), String> = PREVIEW_SURFACES.with(|surfaces| {
                let surfaces = surfaces.borrow();
                if let Some(surface) = surfaces.values().next() {
                    clear_website_data(&surface.webview);
                    return Ok(());
                }
                drop(surfaces);
                let parent = ParentHandle(
                    iced_window
                        .window_handle()
                        .map_err(|error| {
                            format!("could not access the Preview window handle: {error}")
                        })?
                        .as_raw(),
                );
                let temporary = build_surface(
                    parent,
                    PreviewSurfaceProjection {
                        id: PreviewViewId(u64::MAX),
                        generation: PreviewGeneration(0),
                        bounds: PreviewSurfaceBounds {
                            x: 0.0,
                            y: 0.0,
                            width: 1.0,
                            height: 1.0,
                        },
                        corners: crate::ui::primitives::CornerMask::NONE,
                        background: crate::palette::preview_surface(
                            crate::palette::workbench().surface_base,
                        ),
                        presentation: PreviewSurfacePresentation::Inactive,
                        url: "about:blank".to_owned(),
                        read_root: None,
                    },
                    None,
                )?;
                clear_website_data(&temporary.webview);
                Ok(())
            });
            if result.is_ok() {
                PREVIEW_SURFACES.with(|surfaces| surfaces.borrow_mut().clear());
            }
            if let Err(error) = &result {
                let _ = preview_event_channel()
                    .0
                    .try_send(PreviewNativeEvent::WebsiteDataCleared(Err(error.clone())));
            }
            result
        }
        PreviewNativeCommand::Remove(id) => {
            PREVIEW_SURFACES.with(|surfaces| {
                surfaces.borrow_mut().remove(&id);
            });
            Ok(())
        }
        command => PREVIEW_SURFACES.with(|surfaces| {
            let mut surfaces = surfaces.borrow_mut();
            let id = command_id(&command);
            let surface = surfaces
                .get_mut(&id)
                .ok_or_else(|| "the Preview surface is not active".to_owned())?;
            match command {
                PreviewNativeCommand::Navigate {
                    generation, url, ..
                } => {
                    surface.generation.set(generation);
                    *surface.expected_url.borrow_mut() = url.clone();
                    surface.projection.generation = generation;
                    surface.projection.url.clone_from(&url);
                    load_preview_url(
                        &surface.webview,
                        &url,
                        surface.read_root.borrow().as_deref(),
                    )
                }
                PreviewNativeCommand::Back(_) => surface
                    .webview
                    .go_back()
                    .map_err(|error| format!("could not navigate back: {error}")),
                PreviewNativeCommand::Forward(_) => surface
                    .webview
                    .go_forward()
                    .map_err(|error| format!("could not navigate forward: {error}")),
                PreviewNativeCommand::Reload(_) => surface
                    .webview
                    .reload()
                    .map_err(|error| format!("could not reload Preview: {error}")),
                PreviewNativeCommand::Stop(_) => {
                    // SAFETY: the WKWebView belongs to this main-thread bridge.
                    unsafe { surface.webview.webview().stopLoading() };
                    Ok(())
                }
                PreviewNativeCommand::Edit { action, .. } => {
                    surface
                        .webview
                        .focus()
                        .map_err(|error| format!("could not focus Preview: {error}"))?;
                    send_edit_action(action)
                }
                PreviewNativeCommand::Remove(_)
                | PreviewNativeCommand::RefreshSettledSnapshots
                | PreviewNativeCommand::CommitExactOcclusion { .. }
                | PreviewNativeCommand::ClearWebsiteData => unreachable!(),
            }
        }),
    }
}

fn clear_website_data(webview: &WebView) {
    // SAFETY: all objects are main-thread WebKit objects. WebKit retains the
    // completion block until its asynchronous default data-store removal ends.
    unsafe {
        let configuration = webview.webview().configuration();
        let store = configuration.websiteDataStore();
        let mtm = MainThreadMarker::new().expect("Preview bridge must remain on the main thread");
        let all_data_types = WKWebsiteDataStore::allWebsiteDataTypes(mtm);
        let date = NSDate::dateWithTimeIntervalSince1970(0.0);
        let handler = block2_06::RcBlock::new(|| {
            let _ = preview_event_channel()
                .0
                .try_send(PreviewNativeEvent::WebsiteDataCleared(Ok(())));
        });
        store.removeDataOfTypes_modifiedSince_completionHandler(&all_data_types, &date, &handler);
    }
}

fn command_id(command: &PreviewNativeCommand) -> PreviewViewId {
    match command {
        PreviewNativeCommand::Navigate { id, .. }
        | PreviewNativeCommand::Back(id)
        | PreviewNativeCommand::Forward(id)
        | PreviewNativeCommand::Reload(id)
        | PreviewNativeCommand::Stop(id)
        | PreviewNativeCommand::Edit { id, .. }
        | PreviewNativeCommand::Remove(id) => *id,
        PreviewNativeCommand::RefreshSettledSnapshots
        | PreviewNativeCommand::CommitExactOcclusion { .. }
        | PreviewNativeCommand::ClearWebsiteData => unreachable!(),
    }
}

fn send_edit_action(action: crate::preview::PreviewEditCommand) -> Result<(), String> {
    let selector: Sel = match action {
        crate::preview::PreviewEditCommand::Undo => objc2_06::sel!(undo:),
        crate::preview::PreviewEditCommand::Redo => objc2_06::sel!(redo:),
        crate::preview::PreviewEditCommand::Cut => objc2_06::sel!(cut:),
        crate::preview::PreviewEditCommand::Copy => objc2_06::sel!(copy:),
        crate::preview::PreviewEditCommand::Paste => objc2_06::sel!(paste:),
        crate::preview::PreviewEditCommand::SelectAll => objc2_06::sel!(selectAll:),
    };
    // SAFETY: this bridge is invoked only through Iced's main-thread window
    // task. AppKit routes the selector through the active WKWebView responder
    // chain without script injection or retaining native objects elsewhere.
    let sent: bool = unsafe {
        let application: *mut AnyObject =
            objc2_06::msg_send![objc2_06::class!(NSApplication), sharedApplication];
        objc2_06::msg_send![application, sendAction: selector, to: std::ptr::null_mut::<AnyObject>(), from: std::ptr::null_mut::<AnyObject>()]
    };
    sent.then_some(())
        .ok_or_else(|| "the focused Preview did not accept that Edit command".to_owned())
}

fn build_surface(
    parent: ParentHandle,
    projection: PreviewSurfaceProjection,
    configuration: Option<Retained<WKWebViewConfiguration>>,
) -> Result<NativePreviewSurface, String> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| "Preview hosts must be created on AppKit's main thread".to_owned())?;
    let parent_view = parent.view()?;
    let host = NSView::new(mtm);
    host.setAutoresizesSubviews(true);
    host.setHidden(true);
    apply_view_backing_background(&host, projection.background);
    host.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::DuringViewResize);
    parent_view.addSubview(&host);
    apply_host_corners(&host, projection.corners);
    if let Err(error) = set_host_frame(&host, projection.bounds) {
        host.removeFromSuperview();
        return Err(error);
    }
    let host_parent = ParentHandle::for_view(&host);
    let generation = Rc::new(Cell::new(projection.generation));
    let initial_url = if projection.read_root.is_some() {
        "about:blank".to_owned()
    } else {
        projection.url.clone()
    };
    let expected_url = Rc::new(RefCell::new(initial_url.clone()));
    let read_root = Rc::new(RefCell::new(projection.read_root.clone()));
    let builder = configured_builder(
        parent,
        projection.id,
        generation.clone(),
        expected_url.clone(),
        read_root.clone(),
        configuration,
    )
    .with_url(initial_url)
    .with_bounds(wry_bounds(local_surface_bounds(projection.bounds)))
    // Visibility belongs to the bridge-owned host. WebKit stays live inside
    // that host so hiding for an overlay never mutates its geometry.
    .with_visible(true);
    let webview = match builder.build_as_child(&host_parent) {
        Ok(webview) => webview,
        Err(error) => {
            host.removeFromSuperview();
            return Err(format!("could not create Preview surface: {error}"));
        }
    };
    let webview_view = webview.webview();
    apply_view_backing_background(&webview_view, projection.background);
    webview_view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    webview_view.setFrame(ns_rect(local_surface_bounds(projection.bounds)));
    // WKWebView hosts remote layer content. Explicitly select AppKit's
    // live-resize redraw policy so newly exposed extents are repainted
    // instead of showing the remote layer's backing fill.
    webview_view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::DuringViewResize);
    flush_webview_layout(&webview);
    let under_page = surface_color(projection.background);
    // SAFETY: this public API is available on the supported macOS versions.
    unsafe {
        webview_view.setUnderPageBackgroundColor(Some(&under_page));
    }
    // WebKit's remote content process may present the old viewport briefly
    // after the AppKit child view has reached its new bounds. Sibling NSViews
    // are not a reliable cover because WebKit's remote compositor can present
    // above their backing layers during live resize. These host-owned layers
    // have an explicit topmost z-position and cover only the unpresented right
    // and bottom extents. They never scale or replace the live page.
    let host_layer = host
        .layer()
        .ok_or_else(|| "could not create Preview host backing layer".to_owned())?;
    let resize_right_cover = CALayer::layer();
    let resize_bottom_cover = CALayer::layer();
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    for cover in [&resize_right_cover, &resize_bottom_cover] {
        cover.setHidden(true);
        cover.setZPosition(10_000.0);
        apply_layer_background(cover, projection.background);
        host_layer.addSublayer(cover);
    }
    CATransaction::commit();
    if projection.read_root.is_some() {
        *expected_url.borrow_mut() = projection.url.clone();
        load_preview_url(&webview, &projection.url, projection.read_root.as_deref())?;
    }
    let initial_bounds = projection.bounds;
    let mut surface = NativePreviewSurface {
        host,
        webview,
        resize_right_cover,
        resize_bottom_cover,
        presented_content_size: projection.bounds.logical_size(),
        page_canvas_background: None,
        generation,
        expected_url,
        read_root,
        projection,
        host_is_visible: false,
        has_presented_live_frame: false,
        published_snapshot: None,
        geometry_dirty: false,
        snapshot_in_flight: None,
        snapshot_request_epoch: PreviewSnapshotEpoch(0),
        snapshot_published_epoch: PreviewSnapshotEpoch(0),
        snapshot_requested_bounds: None,
        snapshot_failures: 0,
        diagnostic_last_viewport_request: None,
    };
    record_surface_hierarchy(&surface, "surface_created");
    record_surface_geometry(&surface, "surface_created_geometry", initial_bounds);
    request_viewport_diagnostic(&mut surface, "surface_created", initial_bounds);
    Ok(surface)
}

fn load_preview_url(
    webview: &WebView,
    url: &str,
    read_root: Option<&std::path::Path>,
) -> Result<(), String> {
    if let Some(read_root) = read_root {
        let parsed = url::Url::parse(url)
            .map_err(|error| format!("could not parse local Preview URL: {error}"))?;
        let path = parsed
            .to_file_path()
            .map_err(|()| "local Preview URL is not a file path".to_owned())?;
        let path = NSString::from_str(path.to_string_lossy().as_ref());
        let root = NSString::from_str(read_root.to_string_lossy().as_ref());
        let file_url = NSURL::fileURLWithPath(&path);
        let read_access_url = NSURL::fileURLWithPath_isDirectory(&root, true);
        // SAFETY: the URLs were canonicalized and bounded in the platform-neutral
        // Preview model before reaching this main-thread bridge.
        unsafe {
            webview
                .webview()
                .loadFileURL_allowingReadAccessToURL(&file_url, &read_access_url);
        }
        Ok(())
    } else {
        webview
            .load_url(url)
            .map_err(|error| format!("could not navigate Preview: {error}"))
    }
}

fn configured_builder(
    parent: ParentHandle,
    id: PreviewViewId,
    generation: Rc<Cell<PreviewGeneration>>,
    expected_url: Rc<RefCell<String>>,
    read_root: Rc<RefCell<Option<PathBuf>>>,
    configuration: Option<Retained<WKWebViewConfiguration>>,
) -> WebViewBuilder<'static> {
    // Wry's default macOS configuration uses WKWebsiteDataStore.defaultDataStore.
    // Every generic Preview and related popup therefore shares Ultra Terminal's
    // persistent, bundle-scoped login state without exporting it to app models.
    let navigation_root = read_root.clone();
    let title_generation = generation.clone();
    let load_generation = generation.clone();
    let load_expected_url = expected_url.clone();
    let popup_root = read_root.clone();
    let process_generation = generation.clone();
    let mut builder = WebViewBuilder::new()
        .with_devtools(false)
        .with_accept_first_mouse(false)
        .with_navigation_handler(move |url| {
            if native_navigation_allowed(&url, navigation_root.borrow().as_deref()) {
                true
            } else {
                if matches!(
                    crate::preview::resolve_remote_navigation(&url),
                    Ok(crate::preview::PreviewNavigation::External(_))
                ) {
                    let _ = std::process::Command::new("/usr/bin/open")
                        .arg(&url)
                        .spawn();
                }
                false
            }
        })
        .with_permission_handler(|_| PermissionResponse::Default)
        .with_on_web_content_process_terminate_handler(move || {
            let _ = preview_event_channel()
                .0
                .try_send(PreviewNativeEvent::Failed {
                    id,
                    generation: process_generation.get(),
                    message: "The Preview web content process stopped unexpectedly".to_owned(),
                });
        })
        .with_document_title_changed_handler(move |title| {
            let _ = preview_event_channel()
                .0
                .try_send(PreviewNativeEvent::TitleChanged {
                    id,
                    generation: title_generation.get(),
                    title,
                });
        })
        .with_on_page_load_handler(move |event, url| {
            let generation = match event {
                PageLoadEvent::Started => {
                    let mut expected = load_expected_url.borrow_mut();
                    if *expected == url {
                        expected.clear();
                        load_generation.get()
                    } else {
                        let next = load_generation.get().next();
                        load_generation.set(next);
                        next
                    }
                }
                PageLoadEvent::Finished => load_generation.get(),
            };
            match event {
                PageLoadEvent::Started => reset_page_canvas_background(id, generation),
                PageLoadEvent::Finished => request_page_canvas_background(id, generation),
            }
            let native = match event {
                PageLoadEvent::Started => PreviewNativeEvent::LoadStarted {
                    id,
                    generation,
                    url,
                },
                PageLoadEvent::Finished => {
                    let (can_go_back, can_go_forward) = PREVIEW_SURFACES.with(|surfaces| {
                        surfaces
                            .borrow()
                            .get(&id)
                            .map(|surface| {
                                (
                                    surface.webview.can_go_back().unwrap_or(false),
                                    surface.webview.can_go_forward().unwrap_or(false),
                                )
                            })
                            .unwrap_or((false, false))
                    });
                    PreviewNativeEvent::LoadFinished {
                        id,
                        generation,
                        url,
                        can_go_back,
                        can_go_forward,
                    }
                }
            };
            let _ = preview_event_channel().0.try_send(native);
            if matches!(event, PageLoadEvent::Finished) {
                schedule_surface_snapshot(id, generation, false);
            }
        })
        .with_download_started_handler(move |url, destination| {
            let suggested = url::Url::parse(&url)
                .ok()
                .and_then(|url| {
                    url.path_segments()
                        .and_then(|mut segments| segments.next_back())
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "Download".to_owned());
            let Some(path) = rfd::FileDialog::new().set_file_name(&suggested).save_file() else {
                return false;
            };
            *destination = path;
            true
        })
        .with_download_completed_handler(move |url, _, succeeded| {
            let _ = preview_event_channel()
                .0
                .try_send(PreviewNativeEvent::DownloadFinished { id, url, succeeded });
        })
        .with_new_window_req_handler(move |url, features| {
            if !native_navigation_allowed(&url, popup_root.borrow().as_deref()) {
                return NewWindowResponse::Deny;
            }
            let popup_id = PreviewViewId::allocate();
            let popup_projection = PreviewSurfaceProjection {
                id: popup_id,
                generation: PreviewGeneration(1),
                url: url.clone(),
                read_root: popup_root.borrow().clone(),
                bounds: PreviewSurfaceBounds {
                    x: 0.0,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                },
                corners: crate::ui::primitives::CornerMask::NONE,
                background: crate::palette::preview_surface(
                    crate::palette::workbench().surface_base,
                ),
                presentation: PreviewSurfacePresentation::Inactive,
            };
            match build_surface(
                parent,
                popup_projection,
                Some(features.opener.target_configuration),
            ) {
                Ok(surface) => {
                    // SAFETY: WryWebView is declared as an Objective-C subclass
                    // of WKWebView, and WebKit requires the superclass type in
                    // NewWindowResponse.
                    let webview: Retained<WKWebView> =
                        unsafe { Retained::cast_unchecked(surface.webview.webview()) };
                    PREVIEW_SURFACES.with(|surfaces| {
                        surfaces.borrow_mut().insert(popup_id, surface);
                    });
                    let _ = preview_event_channel().0.try_send(
                        PreviewNativeEvent::RelatedPopupCreated {
                            opener_id: id,
                            opener_generation: generation.get(),
                            id: popup_id,
                            generation: PreviewGeneration(1),
                            url,
                        },
                    );
                    NewWindowResponse::Create { webview }
                }
                Err(message) => {
                    let _ = preview_event_channel()
                        .0
                        .try_send(PreviewNativeEvent::Failed {
                            id,
                            generation: generation.get(),
                            message,
                        });
                    NewWindowResponse::Deny
                }
            }
        });
    if let Some(configuration) = configuration {
        builder = builder.with_webview_configuration(configuration);
    }
    builder
}

fn schedule_surface_snapshot(
    id: PreviewViewId,
    generation: PreviewGeneration,
    require_fresh: bool,
) {
    let request = PREVIEW_SURFACES.with(|surfaces| {
        let mut surfaces = surfaces.borrow_mut();
        let surface = surfaces.get_mut(&id)?;
        let bounds_changed = surface.snapshot_requested_bounds != Some(surface.projection.bounds);
        if bounds_changed {
            surface.snapshot_failures = 0;
        }
        if require_fresh
            || bounds_changed
            || (surface.snapshot_in_flight.is_none()
                && surface.snapshot_request_epoch == surface.snapshot_published_epoch)
        {
            surface.snapshot_request_epoch =
                PreviewSnapshotEpoch(surface.snapshot_request_epoch.0.wrapping_add(1));
        }
        surface.snapshot_requested_bounds = Some(surface.projection.bounds);
        if surface.snapshot_in_flight.is_some() {
            return None;
        }
        let epoch = surface.snapshot_request_epoch;
        surface.snapshot_in_flight = Some(epoch);
        write_preview_diagnostic(
            "snapshot_requested",
            serde_json::json!({
                "preview_id": id.0,
                "generation": generation.0,
                "epoch": epoch.0,
                "bounds": diagnostic_bounds(surface.projection.bounds),
                "require_fresh": require_fresh,
            }),
        );
        Some((surface.webview.webview(), surface.projection.bounds, epoch))
    });
    let Some((webview, bounds, epoch)) = request else {
        return;
    };
    // SAFETY: WryWebView is an Objective-C subclass of WKWebView. WebKit
    // retains the completion block until the main-thread snapshot completes.
    let webview: Retained<WKWebView> = unsafe { Retained::cast_unchecked(webview) };
    let handler = block2_06::RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
        let png = snapshot_png(image);
        let (publish, follow_up) = PREVIEW_SURFACES.with(|surfaces| {
            let mut surfaces = surfaces.borrow_mut();
            let Some(surface) = surfaces.get_mut(&id) else {
                return (false, None);
            };
            surface.snapshot_in_flight = None;
            let current_generation = surface.generation.get();
            let exact = surface.snapshot_request_epoch == epoch
                && surface.snapshot_requested_bounds == Some(bounds)
                && preview_snapshot_matches(&surface.projection, generation, bounds.logical_size());
            write_preview_diagnostic(
                "snapshot_completed",
                serde_json::json!({
                    "preview_id": id.0,
                    "generation": generation.0,
                    "current_generation": current_generation.0,
                    "epoch": epoch.0,
                    "bounds": diagnostic_bounds(bounds),
                    "exact": exact,
                    "image_available": png.is_some(),
                }),
            );
            record_surface_geometry(surface, "snapshot_completed_geometry", bounds);
            request_viewport_diagnostic(surface, "snapshot_completed", bounds);
            if !exact {
                let handoff_needs_exact_frame = surface.projection.presentation.snapshot_visible()
                    || (surface.projection.presentation == PreviewSurfacePresentation::Live
                        && !surface.has_presented_live_frame);
                return (
                    false,
                    handoff_needs_exact_frame.then_some(current_generation),
                );
            }
            if png.is_some() {
                clear_resize_exposure(surface, bounds.logical_size());
                surface.snapshot_failures = 0;
                surface.snapshot_published_epoch = epoch;
                surface.published_snapshot = Some((generation, bounds, epoch));
                match surface.projection.presentation {
                    PreviewSurfacePresentation::Inactive => hide_native_surface(surface),
                    PreviewSurfacePresentation::Live => show_native_surface(surface),
                    // The Iced image must be published before the host is
                    // hidden. `CommitExactOcclusion` performs that second
                    // phase after one rendered frame.
                    PreviewSurfacePresentation::Occluded => {}
                }
                return (true, None);
            }
            if surface.snapshot_failures < 2 {
                surface.snapshot_failures += 1;
                return (false, Some(current_generation));
            }
            clear_resize_exposure(surface, surface.projection.bounds.logical_size());
            // A permanently unavailable snapshot must not strand an active
            // tab hidden. The fallback exposes the live host with its themed
            // backing, never a stretched or black image.
            if surface.projection.presentation == PreviewSurfacePresentation::Live {
                show_native_surface(surface);
            } else {
                hide_native_surface(surface);
            }
            (false, None)
        });
        if publish && let Some(png) = png {
            let _ = preview_event_channel()
                .0
                .try_send(PreviewNativeEvent::SnapshotReady {
                    id,
                    generation,
                    size: bounds.logical_size(),
                    epoch,
                    png,
                });
        }
        if let Some(generation) = follow_up {
            schedule_surface_snapshot(id, generation, false);
        }
    });
    unsafe {
        webview.takeSnapshotWithConfiguration_completionHandler(None, &handler);
    }
}

fn schedule_settled_surface_snapshots() {
    let requests = PREVIEW_SURFACES.with(|surfaces| {
        let mut surfaces = surfaces.borrow_mut();
        surfaces
            .iter_mut()
            .filter_map(|(id, surface)| {
                if !surface.geometry_dirty {
                    return None;
                }
                let window = surface.host.window()?;
                if window.inLiveResize() {
                    signal_snapshot_settle();
                    return None;
                }
                surface.geometry_dirty = false;
                Some((*id, surface.generation.get()))
            })
            .collect::<Vec<_>>()
    });
    for (id, generation) in requests {
        schedule_surface_snapshot(id, generation, false);
    }
}

fn snapshot_png(image: *mut NSImage) -> Option<Arc<[u8]>> {
    if image.is_null() {
        return None;
    }
    // SAFETY: WebKit owns `image` for the duration of the completion callback.
    // The encoded NSData is copied before the callback returns.
    unsafe {
        let image = &*image;
        let tiff = image.TIFFRepresentation()?;
        let bitmap = NSBitmapImageRep::imageRepWithData(&tiff)?;
        let properties: Retained<NSDictionary<NSBitmapImageRepPropertyKey, AnyObject>> =
            NSDictionary::new();
        let data =
            bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &properties)?;
        let length = data.length();
        if length == 0 {
            return None;
        }
        let mut bytes = vec![0_u8; length];
        data.getBytes_length(
            std::ptr::NonNull::new(bytes.as_mut_ptr().cast()).expect("nonempty snapshot buffer"),
            length,
        );
        Some(Arc::from(bytes))
    }
}

fn wry_bounds(bounds: PreviewSurfaceBounds) -> Rect {
    Rect {
        position: LogicalPosition::new(bounds.x, bounds.y).into(),
        size: LogicalSize::new(bounds.width.max(1.0), bounds.height.max(1.0)).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{CACornerMask, host_corners, resolved_page_canvas_color};
    use crate::ui::primitives::CornerMask;

    #[test]
    fn native_preview_masks_only_outer_bottom_corners() {
        assert!(host_corners(CornerMask::TOP, false).is_empty());
        let left = CornerMask {
            bottom_left: true,
            ..CornerMask::NONE
        };
        assert_eq!(host_corners(left, false), CACornerMask::LayerMinXMinYCorner);
        assert_eq!(host_corners(left, true), CACornerMask::LayerMinXMaxYCorner);
        assert_eq!(
            host_corners(CornerMask::ALL, false),
            CACornerMask::LayerMinXMinYCorner | CACornerMask::LayerMaxXMinYCorner
        );
    }

    use crate::preview::PreviewSurfaceColor;

    const PANE: PreviewSurfaceColor = PreviewSurfaceColor {
        red: 48,
        green: 52,
        blue: 70,
        alpha: 255,
    };

    #[test]
    fn page_canvas_color_preserves_opaque_document_background() {
        assert_eq!(
            resolved_page_canvas_color("[255,255,255,255]", PANE),
            Some(PreviewSurfaceColor {
                red: 255,
                green: 255,
                blue: 255,
                alpha: 255,
            })
        );
    }

    #[test]
    fn page_canvas_color_composites_translucency_over_the_pane() {
        assert_eq!(
            resolved_page_canvas_color("[248,0,0,128]", PANE),
            Some(PreviewSurfaceColor {
                red: 148,
                green: 26,
                blue: 35,
                alpha: 255,
            })
        );
    }

    #[test]
    fn page_canvas_color_rejects_missing_or_malformed_results() {
        assert_eq!(resolved_page_canvas_color("null", PANE), None);
        assert_eq!(resolved_page_canvas_color("[255,255,255]", PANE), None);
        assert_eq!(resolved_page_canvas_color("not-json", PANE), None);
    }
}
