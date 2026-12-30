//! Core Animation terminal caret.
//!
//! On Apple GPUs every presented Metal frame keeps a large driver-owned
//! working pool resident (see `docs/gpu-memory-footprint.md`). A blinking
//! caret drawn by Metal therefore presents two frames per second forever and
//! holds that pool. This module lets the focused terminal's caret be a
//! Core Animation layer instead. The layer sits on exactly the pixels the
//! Metal caret would cover, and blinking flips its opacity from an AppKit
//! timer. Blinking then sends no message to Iced and presents no frame.
//!
//! The per-frame protocol is:
//!
//! 1. [`CaretFrame`] wraps the window's root element. Its `draw` calls
//!    [`begin_frame`], draws the whole base layer, then calls [`end_frame`].
//! 2. While drawing, the focused terminal canvas calls [`claim`] with the
//!    caret it would paint. When the claim is accepted, the canvas leaves the
//!    caret out of its Metal geometry.
//! 3. [`end_frame`] moves, shows or hides the layer in the same AppKit
//!    run-loop turn that presents the Metal frame. Exactly one of the two
//!    carets is visible.
//! 4. Iced overlays (tooltips, popovers) draw after the base layer. The
//!    wrapper routes them through [`occlude`], which hides the layer when
//!    they cover the caret, matching a Metal caret painted underneath them.
//!
//! When the canvas cannot be matched by a solid rectangle (a block caret over
//! a glyph, which Metal repaints inverted), it does not claim, and the
//! existing Metal blink applies. [`owns_blink`] reports whether the last frame
//! was native, so the Iced blink tick can stay off. A change in ownership is
//! announced through [`ownership_subscription`] so subscriptions re-evaluate.

use std::cell::RefCell;
use std::time::Duration;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::{Color, Element, Event, Length, Rectangle, Size, Subscription, Vector, mouse};
use ultra_terminal_core::CursorShape;

/// Half-period of the caret blink. Matches the Iced fallback tick.
pub const BLINK_INTERVAL: Duration = Duration::from_millis(500);

/// A solid caret in window logical coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NativeCaret {
    pub rect: Rectangle,
    pub color: Color,
    pub blink: bool,
}

/// Whether a caret of `shape` over a cell showing `text` is a plain
/// rectangle. A block caret over a visible glyph repaints the glyph inverted,
/// which a solid layer cannot reproduce.
pub fn is_plain(shape: CursorShape, text: &str) -> bool {
    shape != CursorShape::Block || text.chars().all(char::is_whitespace)
}

/// Whether the native caret is disabled by `ULTRA_TERMINAL_NATIVE_CARET=0`.
pub fn disabled_by_environment() -> bool {
    std::env::var("ULTRA_TERMINAL_NATIVE_CARET").is_ok_and(|value| value.trim() == "0")
}

#[derive(Default)]
struct FrameState {
    drawing: bool,
    claimed: Option<NativeCaret>,
    occluded: bool,
    shown: Option<NativeCaret>,
    owns_blink: bool,
}

thread_local! {
    static FRAME: RefCell<FrameState> = RefCell::new(FrameState::default());
}

/// Starts a base-layer draw.
pub fn begin_frame() {
    FRAME.with(|frame| {
        let mut frame = frame.borrow_mut();
        frame.drawing = true;
        frame.claimed = None;
        frame.occluded = false;
    });
}

/// Offers `caret` to the native layer. Returns `true` when the layer will
/// paint it, in which case the caller must not paint a Metal caret.
///
/// Claims are refused outside a [`CaretFrame`] draw (for example offscreen
/// captures), when no layer host is attached, and for a second caret in the
/// same frame.
pub fn claim(caret: NativeCaret) -> bool {
    if !platform::available() {
        return false;
    }
    FRAME.with(|frame| {
        let mut frame = frame.borrow_mut();
        if !frame.drawing || frame.claimed.is_some() {
            return false;
        }
        frame.claimed = Some(caret);
        true
    })
}

/// Ends a base-layer draw and applies the claimed caret to the layer.
pub fn end_frame() {
    let changed = FRAME.with(|frame| {
        let mut frame = frame.borrow_mut();
        frame.drawing = false;
        let claimed = frame.claimed.take();
        // An occluded caret stays claimed (Metal must not paint it over the
        // occluder either) but the layer is hidden.
        let shown = claimed.filter(|_| !frame.occluded);
        frame.shown = shown;
        platform::apply(shown);
        let owns_blink = claimed.is_some_and(|caret| caret.blink);
        let changed = owns_blink != frame.owns_blink;
        frame.owns_blink = owns_blink;
        changed
    });
    if changed {
        platform::notify_ownership_changed();
    }
}

/// Reports content painted at `bounds` after the terminal canvas: a
/// base-layer [`Occluder`] during the frame, or an Iced overlay after it.
/// The native caret is hidden when that content covers it, matching a Metal
/// caret painted underneath.
pub fn occlude(bounds: Rectangle) {
    let hide = FRAME.with(|frame| {
        let mut frame = frame.borrow_mut();
        if frame.drawing {
            if frame
                .claimed
                .is_some_and(|caret| caret.rect.intersects(&bounds))
            {
                frame.occluded = true;
            }
            return false;
        }
        let covered = frame
            .shown
            .is_some_and(|caret| caret.rect.intersects(&bounds));
        if covered {
            frame.shown = None;
        }
        covered
    });
    if hide {
        platform::hide();
    }
}

/// Whether the last drawn frame handed a blinking caret to the native layer.
pub fn owns_blink() -> bool {
    FRAME.with(|frame| frame.borrow().owns_blink)
}

/// Fires when [`owns_blink`] changes, so subscriptions are rebuilt.
pub fn ownership_subscription() -> Subscription<()> {
    platform::ownership_subscription()
}

/// Whether a native caret host is attached to the window.
pub fn available() -> bool {
    platform::available()
}

/// Snaps a logical rectangle to physical pixel edges using the GPU's
/// pixel-centre coverage rule, then flips it into a bottom-left origin when
/// the host is not flipped. Returns `(x, y, width, height)` in host points.
pub fn layer_frame(rect: Rectangle, scale: f64, host_height: f64, flipped: bool) -> [f64; 4] {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let edge = |value: f32| (f64::from(value) * scale - 0.5).ceil() / scale;
    let left = edge(rect.x);
    let right = edge(rect.x + rect.width);
    let top = edge(rect.y);
    let bottom = edge(rect.y + rect.height);
    let width = (right - left).max(0.0);
    let height = (bottom - top).max(0.0);
    let y = if flipped { top } else { host_height - bottom };
    [left, y, width, height]
}

/// Root wrapper that brackets the base-layer draw with [`begin_frame`] and
/// [`end_frame`] and reports overlays through [`occlude`].
pub struct CaretFrame<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    role: Role,
}

#[derive(Clone, PartialEq, Eq)]
enum Role {
    Accessible(String, bool, crate::accessibility::Action),
    /// The window root: brackets the frame.
    Frame,
    /// Base-layer content painted above terminals (for example toasts).
    Occluder,
}

impl<'a, Message, Theme, Renderer> CaretFrame<'a, Message, Theme, Renderer> {
    pub fn new(content: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        Self {
            content: content.into(),
            role: Role::Frame,
        }
    }
}

pub fn accessible<'a, Message: 'a>(
    label: impl Into<String>,
    selected: bool,
    action: crate::accessibility::Action,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    CaretFrame {
        content: content.into(),
        role: Role::Accessible(label.into(), selected, action),
    }
    .into()
}

/// Marks base-layer content that is painted above terminal panes, so a
/// native caret underneath it is hidden.
pub fn occluder<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> CaretFrame<'a, Message, Theme, Renderer> {
    CaretFrame {
        content: content.into(),
        role: Role::Occluder,
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for CaretFrame<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(child.size(), vec![child])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        match &self.role {
            Role::Accessible(label, selected, action) => {
                crate::accessibility::record(label, *selected, action, layout.bounds(), viewport)
            }
            Role::Frame => {
                crate::accessibility::begin();
                begin_frame();
            }
            Role::Occluder => occlude(layout.bounds()),
        }
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            child_layout(layout),
            cursor,
            viewport,
        );
        if self.role == Role::Frame {
            end_frame();
            crate::accessibility::finish();
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            child_layout(layout),
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            child_layout(layout),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            child_layout(layout),
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(
                &mut tree.children[0],
                child_layout(layout),
                renderer,
                viewport,
                translation,
            )
            .map(|inner| overlay::Element::new(Box::new(OccludingOverlay { inner })))
    }
}

fn child_layout(layout: Layout<'_>) -> Layout<'_> {
    layout
        .children()
        .next()
        .expect("CaretFrame lays out exactly one child")
}

impl<'a, Message, Theme, Renderer> From<CaretFrame<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn from(frame: CaretFrame<'a, Message, Theme, Renderer>) -> Self {
        Element::new(frame)
    }
}

struct OccludingOverlay<'a, Message, Theme, Renderer> {
    inner: overlay::Element<'a, Message, Theme, Renderer>,
}

impl<Message, Theme, Renderer> overlay::Overlay<Message, Theme, Renderer>
    for OccludingOverlay<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        self.inner.as_overlay_mut().layout(renderer, bounds)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        occlude(layout.bounds());
        self.inner
            .as_overlay()
            .draw(renderer, theme, style, layout, cursor);
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.inner
            .as_overlay_mut()
            .operate(layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        self.inner
            .as_overlay_mut()
            .update(event, layout, cursor, renderer, clipboard, shell);
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.inner
            .as_overlay()
            .mouse_interaction(layout, cursor, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        layout: Layout<'b>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.inner
            .as_overlay_mut()
            .overlay(layout, renderer)
            .map(|inner| overlay::Element::new(Box::new(OccludingOverlay { inner })))
    }

    fn index(&self) -> f32 {
        self.inner.as_overlay().index()
    }
}

#[cfg(target_os = "macos")]
pub use platform::attach;

#[cfg(target_os = "macos")]
mod platform {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::OnceLock;

    use block2_06::RcBlock;
    use futures::SinkExt;
    use iced::Subscription;
    use objc2_06::rc::Retained;
    use objc2_06::runtime::{AnyClass, AnyObject, Bool};
    use objc2_06::{MainThreadMarker, msg_send};
    use objc2_app_kit_06::{NSColor, NSColorSpace, NSView};
    use objc2_foundation_06::{NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSTimer};
    use objc2_quartz_core_06::{CALayer, CATransaction};

    use super::{BLINK_INTERVAL, NativeCaret, layer_frame};

    struct Host {
        view: Retained<NSView>,
        caret: Option<Retained<CALayer>>,
        parent: Option<Retained<CALayer>>,
        metal: Option<Retained<CALayer>>,
        applied: Option<NativeCaret>,
        visible_phase: bool,
        timer: Option<Retained<NSTimer>>,
    }

    thread_local! {
        static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    }

    static OWNERSHIP: OnceLock<(
        crossbeam_channel::Sender<()>,
        crossbeam_channel::Receiver<()>,
    )> = OnceLock::new();

    fn ownership_channel() -> &'static (
        crossbeam_channel::Sender<()>,
        crossbeam_channel::Receiver<()>,
    ) {
        OWNERSHIP.get_or_init(|| crossbeam_channel::bounded(1))
    }

    /// Attaches the caret host to the window's content view. Must be called
    /// on the main thread with a live `NSView`.
    pub fn attach(ns_view: NonNull<c_void>) {
        if super::disabled_by_environment() || MainThreadMarker::new().is_none() {
            return;
        }
        // SAFETY: the caller passes the live AppKit content view from the
        // window's raw handle on the main thread; retaining keeps it alive.
        let Some(view) = (unsafe { Retained::retain(ns_view.as_ptr().cast::<NSView>()) }) else {
            return;
        };
        HOST.with(|host| {
            let mut host = host.borrow_mut();
            if host.as_ref().is_some_and(|existing| existing.view == view) {
                return;
            }
            if let Some(previous) = host.take() {
                stop_timer(previous.timer);
                if let Some(caret) = previous.caret {
                    caret.removeFromSuperlayer();
                }
            }
            *host = Some(Host {
                view,
                caret: None,
                parent: None,
                metal: None,
                applied: None,
                visible_phase: true,
                timer: None,
            });
        });
    }

    /// Whether a host is attached and its layers can show a caret. Checked
    /// on every claim so the canvas keeps its Metal caret whenever the layer
    /// could not be displayed.
    pub fn available() -> bool {
        HOST.with(|host| {
            host.borrow()
                .as_ref()
                .is_some_and(|host| caret_layers(&host.view).is_some())
        })
    }

    pub fn notify_ownership_changed() {
        let _ = ownership_channel().0.try_send(());
    }

    pub fn ownership_subscription() -> Subscription<()> {
        Subscription::run(ownership_stream)
    }

    fn ownership_stream() -> impl futures::Stream<Item = ()> {
        let receiver = ownership_channel().1.clone();
        iced::stream::channel(1, async move |mut output| {
            std::thread::spawn(move || {
                while receiver.recv().is_ok() {
                    if futures::executor::block_on(output.send(())).is_err() {
                        break;
                    }
                }
            });
            futures::future::pending::<()>().await;
        })
    }

    pub fn hide() {
        HOST.with(|host| {
            let mut host = host.borrow_mut();
            let Some(host) = host.as_mut() else {
                return;
            };
            stop_timer(host.timer.take());
            host.applied = None;
            if let Some(caret) = &host.caret {
                CATransaction::setDisableActions(true);
                caret.setHidden(true);
            }
        });
    }

    pub fn apply(caret: Option<NativeCaret>) {
        let Some(caret) = caret else {
            hide();
            return;
        };
        HOST.with(|cell| {
            let mut guard = cell.borrow_mut();
            let Some(host) = guard.as_mut() else {
                return;
            };
            let Some((metal, parent)) = caret_layers(&host.view) else {
                return;
            };
            CATransaction::setDisableActions(true);
            let layer = ensure_layer(host, &parent, &metal);
            let previous = host.applied;
            if previous.map(|p| (p.rect, p.color)) != Some((caret.rect, caret.color)) {
                // The caret lives beside the Metal layer, so place it in the
                // parent's coordinates relative to the Metal layer's frame.
                let metal_frame = metal.frame();
                let [x, y, width, height] = layer_frame(
                    caret.rect,
                    metal.contentsScale(),
                    metal_frame.size.height,
                    parent.isGeometryFlipped(),
                );
                layer.setFrame(NSRect::new(
                    NSPoint::new(metal_frame.origin.x + x, metal_frame.origin.y + y),
                    NSSize::new(width, height),
                ));
                if previous.map(|p| p.color) != Some(caret.color) {
                    let color = display_color(&host.view, caret.color);
                    layer.setBackgroundColor(Some(&color.CGColor()));
                }
                // Any move or recolour restarts the blink on the visible
                // phase, like a key press does for the Metal caret.
                host.visible_phase = true;
                layer.setOpacity(1.0);
                stop_timer(host.timer.take());
            }
            layer.setHidden(false);
            host.applied = Some(caret);
            if !caret.blink {
                stop_timer(host.timer.take());
                host.visible_phase = true;
                layer.setOpacity(1.0);
            } else if host.timer.is_none() {
                host.timer = Some(start_timer());
            }
        });
    }

    fn ensure_layer(
        host: &mut Host,
        parent: &Retained<CALayer>,
        metal: &Retained<CALayer>,
    ) -> Retained<CALayer> {
        let layer = host
            .caret
            .get_or_insert_with(|| {
                let layer = CALayer::new();
                layer.setHidden(true);
                layer
            })
            .clone();
        if host.parent.as_ref() != Some(parent)
            || host.metal.as_ref() != Some(metal)
            || layer.superlayer().as_ref() != Some(parent)
        {
            layer.removeFromSuperlayer();
            // Directly above the Metal layer: over the terminal, but still
            // under sibling views (web previews) stacked above it.
            parent.insertSublayer_above(&layer, Some(metal));
            host.parent = Some(parent.clone());
            host.metal = Some(metal.clone());
            host.applied = None;
        }
        layer
    }

    /// The Metal layer wgpu presents into and the layer that hosts the caret
    /// beside it. A `CAMetalLayer` does not composite its own sublayers, so
    /// the caret must be a sibling stacked directly above it.
    fn caret_layers(view: &NSView) -> Option<(Retained<CALayer>, Retained<CALayer>)> {
        let metal = metal_layer(view)?;
        let parent = metal.superlayer()?;
        Some((metal, parent))
    }

    /// The `CAMetalLayer` wgpu presents into: the view's own layer, or the
    /// observer sublayer wgpu installs when the view's layer is not Metal.
    ///
    /// The view can hold more than one observer layer (each surface wgpu
    /// creates adds one, and earlier ones stay behind, covered). Sublayers
    /// later in the array are drawn on top, so the topmost one is the layer
    /// on screen.
    fn metal_layer(view: &NSView) -> Option<Retained<CALayer>> {
        let class = AnyClass::get(c"CAMetalLayer")?;
        let root = view.layer()?;
        let is_metal = |layer: &CALayer| -> bool {
            // SAFETY: isKindOfClass: is defined on every NSObject.
            let result: Bool = unsafe { msg_send![layer, isKindOfClass: class] };
            result.as_bool()
        };
        if is_metal(&root) {
            return Some(root);
        }
        // SAFETY: -[CALayer sublayers] returns an NSArray of CALayer or nil.
        let sublayers: *mut AnyObject = unsafe { msg_send![&*root, sublayers] };
        if sublayers.is_null() {
            return None;
        }
        // SAFETY: `sublayers` is a live NSArray for the rest of this turn.
        let count: usize = unsafe { msg_send![sublayers, count] };
        (0..count).rev().find_map(|index| {
            // SAFETY: index < count; objectAtIndex: returns a CALayer.
            let layer: *mut CALayer = unsafe { msg_send![sublayers, objectAtIndex: index] };
            // SAFETY: the array keeps the layer alive; retain it for the caller.
            let layer = unsafe { Retained::retain(layer) }?;
            is_metal(&layer).then_some(layer)
        })
    }

    /// Colour in the window's colour space. The Metal layer is presented
    /// without colour matching, so its sRGB-encoded bytes are shown as the
    /// display's native colour space. Interpreting the caret's components in
    /// that same space keeps both carets byte-identical on screen.
    fn display_color(view: &NSView, color: iced::Color) -> Retained<NSColor> {
        let components = [
            f64::from(color.r),
            f64::from(color.g),
            f64::from(color.b),
            f64::from(color.a),
        ];
        let space: Option<Retained<NSColorSpace>> =
            view.window().and_then(|window| window.colorSpace());
        match space {
            // SAFETY: `components` holds `count` CGFloats for an RGB space.
            Some(space) if space.numberOfColorComponents() == 3 => unsafe {
                NSColor::colorWithColorSpace_components_count(
                    &space,
                    NonNull::new_unchecked(components.as_ptr().cast_mut()),
                    components.len() as isize,
                )
            },
            _ => NSColor::colorWithSRGBRed_green_blue_alpha(
                components[0],
                components[1],
                components[2],
                components[3],
            ),
        }
    }

    fn start_timer() -> Retained<NSTimer> {
        let block = RcBlock::new(|_timer: NonNull<NSTimer>| {
            HOST.with(|host| {
                let mut host = host.borrow_mut();
                let Some(host) = host.as_mut() else {
                    return;
                };
                host.visible_phase = !host.visible_phase;
                if let Some(caret) = &host.caret {
                    CATransaction::setDisableActions(true);
                    caret.setOpacity(if host.visible_phase { 1.0 } else { 0.0 });
                }
            });
        });
        // SAFETY: the timer is created, scheduled and invalidated on the main
        // run loop only; the block never leaves the main thread.
        unsafe {
            let timer = NSTimer::timerWithTimeInterval_repeats_block(
                BLINK_INTERVAL.as_secs_f64(),
                true,
                &block,
            );
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        }
    }

    fn stop_timer(timer: Option<Retained<NSTimer>>) {
        if let Some(timer) = timer {
            timer.invalidate();
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use iced::Subscription;

    use super::NativeCaret;

    pub fn available() -> bool {
        false
    }
    pub fn apply(_caret: Option<NativeCaret>) {}
    pub fn hide() {}
    pub fn notify_ownership_changed() {}
    pub fn ownership_subscription() -> Subscription<()> {
        Subscription::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_solid_carets_are_plain() {
        assert!(is_plain(CursorShape::Bar, "x"));
        assert!(is_plain(CursorShape::Underline, "x"));
        assert!(is_plain(CursorShape::Block, ""));
        assert!(is_plain(CursorShape::Block, " "));
        assert!(!is_plain(CursorShape::Block, "x"));
    }

    #[test]
    fn layer_frame_snaps_to_pixel_centres_and_flips() {
        let rect = Rectangle {
            x: 10.3,
            y: 20.0,
            width: 8.4,
            height: 17.0,
        };
        // 2x: edges at 20.6->21px, 37.4->37px; top 40px, bottom 74px.
        let [x, y, width, height] = layer_frame(rect, 2.0, 100.0, true);
        assert_eq!((x, y, width, height), (10.5, 20.0, 8.0, 17.0));
        let [_, y, _, _] = layer_frame(rect, 2.0, 100.0, false);
        assert_eq!(y, 100.0 - 37.0);
    }

    #[test]
    fn occluders_drawn_after_a_claim_hide_only_an_overlapping_caret() {
        let caret = NativeCaret {
            rect: Rectangle::new(iced::Point::new(10.0, 10.0), Size::new(2.0, 10.0)),
            color: Color::WHITE,
            blink: true,
        };
        FRAME.with(|frame| {
            let mut frame = frame.borrow_mut();
            frame.drawing = true;
            frame.claimed = Some(caret);
            frame.occluded = false;
        });
        occlude(Rectangle::new(
            iced::Point::new(50.0, 50.0),
            Size::new(10.0, 10.0),
        ));
        assert!(!FRAME.with(|frame| frame.borrow().occluded));
        occlude(Rectangle::new(
            iced::Point::new(5.0, 5.0),
            Size::new(10.0, 10.0),
        ));
        assert!(FRAME.with(|frame| frame.borrow().occluded));
        end_frame();
        // Still owned (Metal must not paint it) but not shown.
        assert!(owns_blink());
        assert!(FRAME.with(|frame| frame.borrow().shown.is_none()));
        begin_frame();
        end_frame();
        assert!(!owns_blink());
    }

    #[test]
    fn claims_need_a_frame_and_a_host() {
        // No host is attached in unit tests, so claims are always refused and
        // the Metal caret stays authoritative.
        begin_frame();
        assert!(!claim(NativeCaret {
            rect: Rectangle::new(iced::Point::ORIGIN, Size::new(2.0, 10.0)),
            color: Color::WHITE,
            blink: true,
        }));
        end_frame();
        assert!(!owns_blink());
    }
}
