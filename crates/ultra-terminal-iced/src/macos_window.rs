//! macOS window integration for packaged workbench previews.
//!
//! This module is the only place allowed to alter native window geometry or
//! arbitrate AppKit-owned titlebar interactions.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::OnceLock;

use block2::RcBlock;
use futures::SinkExt;
use iced::window::raw_window_handle::RawWindowHandle;
use iced::{Subscription, window};
use objc2::rc::Retained;
use objc2::{
    ClassType, msg_send_id,
    runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSMenu,
    NSMenuItem, NSScreen, NSView, NSWindow, NSWindowButton, NSWindowDidExitFullScreenNotification,
    NSWindowDidResizeNotification, NSWindowStyleMask, NSWindowWillCloseNotification,
};
use objc2_foundation::{
    CGFloat, MainThreadMarker, NSNotification, NSNotificationCenter, NSObject, NSRect, NSString,
};
use serde::Serialize;

const TOP_PLANE_HEIGHT: CGFloat = 46.0;
const TRAFFIC_LIGHT_CENTER_FROM_TOP: CGFloat = TOP_PLANE_HEIGHT / 2.0;
const TRAFFIC_LIGHT_CENTER_FROM_LEADING: CGFloat = TOP_PLANE_HEIGHT / 2.0;
const NONDRAGGABLE_CONTENT_VIEW_CLASS: &str = "UltraTerminalNonDraggableWinitView";
const COMMAND_TARGET_CLASS: &str = "UltraTerminalNativeMenuTarget";

use crate::app::commands::{NativeMenu, NativeMenuItemProjection, NativeMenuProjection};

static NATIVE_MENU_CHANNEL: OnceLock<(
    crossbeam_channel::Sender<String>,
    crossbeam_channel::Receiver<String>,
)> = OnceLock::new();

struct NativeMenuState {
    _target: Retained<AnyObject>,
    command_ids: HashMap<isize, String>,
    projection: NativeMenuProjection,
}

thread_local! {
    static NATIVE_MENU_STATE: RefCell<Option<NativeMenuState>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MacWindowChrome {
    pub constrain_to_screen: bool,
}

struct NativeWindowObservers {
    resize: Retained<NSObject>,
    exit_fullscreen: Retained<NSObject>,
    close: Retained<NSObject>,
}

thread_local! {
    static WINDOW_OBSERVERS: RefCell<HashMap<isize, NativeWindowObservers>> =
        RefCell::new(HashMap::new());
}

#[derive(Clone, Debug, Serialize)]
pub struct MacWindowChromeReport {
    pub window_number: isize,
    pub backing_scale: f64,
    pub automatic_titlebar_drag_disabled: bool,
    pub top_plane_height: f64,
    pub target_center_from_top: f64,
    pub target_center_from_leading: f64,
    pub corner_treatment: &'static str,
    pub fullscreen: bool,
    pub buttons: Vec<NativeButtonReport>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NativeButtonReport {
    pub role: &'static str,
    pub before_center_from_top: f64,
    pub after_center_from_top: f64,
    pub before_center_from_leading: f64,
    pub after_center_from_leading: f64,
    pub frame_before: FrameReport,
    pub frame_after: FrameReport,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct FrameReport {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl MacWindowChrome {
    pub fn apply(self, iced_window: &dyn window::Window) -> Result<MacWindowChromeReport, String> {
        let raw_handle = iced_window
            .window_handle()
            .map_err(|error| format!("could not access the native window handle: {error}"))?
            .as_raw();
        let RawWindowHandle::AppKit(handle) = raw_handle else {
            return Err("the native window is not an AppKit window".to_owned());
        };

        // SAFETY: AppKit's raw window handle owns this NSView for at least the
        // duration of the Iced `window::run` callback. The callback runs on the
        // window event thread.
        let content_view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
        disable_automatic_titlebar_drag(content_view)?;
        crate::native_caret::attach(handle.ns_view);
        let ns_window = content_view
            .window()
            .ok_or_else(|| "the AppKit content view has no owning NSWindow".to_owned())?;
        AX_VIEW.with_borrow_mut(|slot| {
            *slot = ns_window
                .contentView()
                .as_ref()
                .map(objc2::rc::Weak::from_retained);
        });
        let newly_registered = install_window_observers(&ns_window)?;
        if newly_registered && self.constrain_to_screen {
            constrain_to_active_screen(&ns_window)?;
        }
        apply_to_window(&ns_window)
    }
}

extern "C" fn content_view_disables_automatic_window_drag(
    _view: &AnyObject,
    _selector: Sel,
) -> Bool {
    Bool::new(automatic_titlebar_drag_allowed())
}

const fn automatic_titlebar_drag_allowed() -> bool {
    false
}

fn disable_automatic_titlebar_drag(content_view: &NSView) -> Result<(), String> {
    let current_class = content_view.class();
    if current_class.name() == NONDRAGGABLE_CONTENT_VIEW_CLASS {
        return Ok(());
    }

    let subclass = if let Some(subclass) = AnyClass::get(NONDRAGGABLE_CONTENT_VIEW_CLASS) {
        if !subclass
            .superclass()
            .is_some_and(|superclass| std::ptr::eq(superclass, current_class))
        {
            return Err(format!(
                "AppKit class {NONDRAGGABLE_CONTENT_VIEW_CLASS} is not a subclass of {}",
                current_class.name()
            ));
        }
        subclass
    } else {
        let mut builder = ClassBuilder::new(NONDRAGGABLE_CONTENT_VIEW_CLASS, current_class)
            .ok_or_else(|| {
                format!(
                    "could not create AppKit class {NONDRAGGABLE_CONTENT_VIEW_CLASS} from {}",
                    current_class.name()
                )
            })?;
        // SAFETY: `mouseDownCanMoveWindow` takes no arguments beyond the
        // Objective-C receiver and selector and returns an Objective-C BOOL.
        // The subclass adds no ivars and inherits every WinitView behavior
        // except AppKit's automatic titlebar-drag eligibility.
        unsafe {
            builder.add_method(
                sel!(mouseDownCanMoveWindow),
                content_view_disables_automatic_window_drag as extern "C" fn(_, _) -> _,
            );
        }
        builder.register()
    };

    // SAFETY: The new class is a direct subclass of the live WinitView class,
    // adds no ivars, and overrides one signature-compatible AppKit query. The
    // callback runs on the AppKit window thread before pointer interaction.
    let previous_class = unsafe { AnyObject::set_class(content_view, subclass) };
    if !std::ptr::eq(previous_class, current_class) {
        return Err(format!(
            "AppKit content view changed class while disabling automatic titlebar dragging (expected {}, found {})",
            current_class.name(),
            previous_class.name()
        ));
    }
    Ok(())
}

pub fn native_menu_command_subscription() -> Subscription<String> {
    Subscription::run(native_menu_command_stream)
}

fn native_menu_command_stream() -> impl futures::Stream<Item = String> {
    let receiver = native_menu_channel().1.clone();
    iced::stream::channel(8, async move |mut output| {
        std::thread::spawn(move || {
            while let Ok(command_id) = receiver.recv() {
                if futures::executor::block_on(output.send(command_id)).is_err() {
                    break;
                }
            }
        });
        futures::future::pending::<()>().await;
    })
}

fn native_menu_channel() -> &'static (
    crossbeam_channel::Sender<String>,
    crossbeam_channel::Receiver<String>,
) {
    NATIVE_MENU_CHANNEL.get_or_init(crossbeam_channel::unbounded)
}

extern "C" fn perform_native_menu_command(
    _target: &AnyObject,
    _selector: Sel,
    sender: &NSMenuItem,
) {
    let tag = unsafe { sender.tag() };
    NATIVE_MENU_STATE.with(|state| {
        let command_id = state
            .borrow()
            .as_ref()
            .and_then(|state| state.command_ids.get(&tag))
            .cloned();
        if let Some(command_id) = command_id {
            let _ = native_menu_channel().0.try_send(command_id);
        }
    });
}

#[cfg(ultra_sparkle)]
extern "C" fn updater_requested_quit() {
    let _ = native_menu_channel()
        .0
        .try_send("application.quit".to_owned());
}

pub fn sync_native_menu(projection: &NativeMenuProjection) -> Result<(), String> {
    if NATIVE_MENU_STATE.with(|state| {
        state
            .borrow()
            .as_ref()
            .is_some_and(|state| state.projection == *projection)
    }) {
        write_native_menu_report(projection);
        return Ok(());
    }
    let marker = MainThreadMarker::new()
        .ok_or_else(|| "native menu synchronization must run on the AppKit thread".to_owned())?;
    let application = NSApplication::sharedApplication(marker);
    #[cfg(ultra_sparkle)]
    crate::updates::start(updater_requested_quit);
    let target_class = native_menu_target_class()?;
    let target: Retained<AnyObject> = unsafe { msg_send_id![target_class, new] };
    let main_menu = new_menu(crate::product::NAME, marker);
    let mut command_ids = HashMap::new();
    let mut next_tag = 1isize;

    for group in &projection.menus {
        match group.menu {
            NativeMenu::Application => install_application_menu(
                &main_menu,
                &application,
                &target,
                &group.items,
                &mut command_ids,
                &mut next_tag,
                marker,
            ),
            NativeMenu::Help => {
                let submenu = install_projected_menu(
                    &main_menu,
                    &target,
                    &group.label,
                    &group.items,
                    &mut command_ids,
                    &mut next_tag,
                    marker,
                );
                unsafe { application.setHelpMenu(Some(&submenu)) };
            }
            NativeMenu::Window => install_window_menu(&main_menu, &application, marker),
            _ => {
                install_projected_menu(
                    &main_menu,
                    &target,
                    &group.label,
                    &group.items,
                    &mut command_ids,
                    &mut next_tag,
                    marker,
                );
            }
        }
    }
    application.setMainMenu(Some(&main_menu));
    NATIVE_MENU_STATE.with(|state| {
        *state.borrow_mut() = Some(NativeMenuState {
            _target: target,
            command_ids,
            projection: projection.clone(),
        });
    });
    write_native_menu_report(projection);
    Ok(())
}

pub fn show_native_context_menu(
    title: &str,
    items: &[NativeMenuItemProjection],
) -> Result<(), String> {
    let marker = MainThreadMarker::new()
        .ok_or_else(|| "native context menus must run on the AppKit thread".to_owned())?;
    let application = NSApplication::sharedApplication(marker);
    let event = application
        .currentEvent()
        .ok_or_else(|| "the native context-menu event is no longer available".to_owned())?;
    let view = application
        .keyWindow()
        .and_then(|window| window.contentView())
        .ok_or_else(|| {
            concat!(
                "the active ",
                env!("ULTRA_PRODUCT_NAME"),
                " window has no content view"
            )
            .to_owned()
        })?;
    let menu = new_menu(title, marker);
    unsafe {
        menu.setAutoenablesItems(false);
        // These are application-owned editor, address, and file-tree menus,
        // not credential entry surfaces. Prevent AppKit plug-ins from appending
        // AutoFill or other unrelated system contributions to the registry
        // projection.
        menu.setAllowsContextMenuPlugIns(false);
    }

    NATIVE_MENU_STATE.with(|state| -> Result<(), String> {
        let mut state = state.borrow_mut();
        let state = state
            .as_mut()
            .ok_or_else(|| "the shared native command menu is not installed".to_owned())?;
        let mut next_tag = state
            .command_ids
            .keys()
            .copied()
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let projected = items.iter().collect::<Vec<_>>();
        add_projected_sections(
            &menu,
            &state._target,
            &projected,
            &mut state.command_ids,
            &mut next_tag,
            marker,
        );
        Ok(())
    })?;

    // AppKit owns presentation and dismissal, while every action still returns
    // through the registry-backed native command channel above.
    unsafe { NSMenu::popUpContextMenu_withEvent_forView(&menu, &event, &view) };
    Ok(())
}

fn native_menu_target_class() -> Result<&'static AnyClass, String> {
    if let Some(class) = AnyClass::get(COMMAND_TARGET_CLASS) {
        return Ok(class);
    }
    let superclass = AnyClass::get("NSObject")
        .ok_or_else(|| "AppKit NSObject class is unavailable".to_owned())?;
    let mut builder = ClassBuilder::new(COMMAND_TARGET_CLASS, superclass)
        .ok_or_else(|| "could not create the native menu action target".to_owned())?;
    unsafe {
        builder.add_method(
            sel!(performUltraTerminalCommand:),
            perform_native_menu_command as extern "C" fn(_, _, _),
        );
    }
    Ok(builder.register())
}

fn install_application_menu(
    main_menu: &NSMenu,
    application: &NSApplication,
    target: &AnyObject,
    items: &[NativeMenuItemProjection],
    command_ids: &mut HashMap<isize, String>,
    next_tag: &mut isize,
    marker: MainThreadMarker,
) {
    let menu = new_menu(crate::product::NAME, marker);
    add_system_item(
        &menu,
        concat!("About ", env!("ULTRA_PRODUCT_NAME")),
        Some(sel!(orderFrontStandardAboutPanel:)),
        "",
        NSEventModifierFlags::empty(),
        marker,
    );
    if let Some(item) = items
        .iter()
        .find(|item| item.command_id == "application.updates.check")
    {
        add_projected_item(&menu, target, item, command_ids, next_tag, marker);
    }
    menu.addItem(&NSMenuItem::separatorItem(marker));
    if let Some(item) = items
        .iter()
        .find(|item| item.command_id == "application.preferences.open")
    {
        add_projected_item(&menu, target, item, command_ids, next_tag, marker);
    }
    menu.addItem(&NSMenuItem::separatorItem(marker));
    let services = new_menu("Services", marker);
    let services_item = new_item("Services", None, "", marker);
    services_item.setSubmenu(Some(&services));
    menu.addItem(&services_item);
    unsafe { application.setServicesMenu(Some(&services)) };
    menu.addItem(&NSMenuItem::separatorItem(marker));
    add_system_item(
        &menu,
        concat!("Hide ", env!("ULTRA_PRODUCT_NAME")),
        Some(sel!(hide:)),
        "h",
        NSEventModifierFlags::NSEventModifierFlagCommand,
        marker,
    );
    add_system_item(
        &menu,
        "Hide Others",
        Some(sel!(hideOtherApplications:)),
        "h",
        NSEventModifierFlags::NSEventModifierFlagCommand
            | NSEventModifierFlags::NSEventModifierFlagOption,
        marker,
    );
    add_system_item(
        &menu,
        "Show All",
        Some(sel!(unhideAllApplications:)),
        "",
        NSEventModifierFlags::empty(),
        marker,
    );
    menu.addItem(&NSMenuItem::separatorItem(marker));
    if let Some(item) = items
        .iter()
        .find(|item| item.command_id == "application.quit")
    {
        add_projected_item(&menu, target, item, command_ids, next_tag, marker);
    }
    add_submenu(main_menu, crate::product::NAME, &menu, marker);
}

fn install_projected_menu(
    main_menu: &NSMenu,
    target: &AnyObject,
    label: &str,
    items: &[NativeMenuItemProjection],
    command_ids: &mut HashMap<isize, String>,
    next_tag: &mut isize,
    marker: MainThreadMarker,
) -> Retained<NSMenu> {
    let menu = new_menu(label, marker);
    unsafe { menu.setAutoenablesItems(false) };
    let direct = items
        .iter()
        .filter(|item| item.submenu.is_none())
        .collect::<Vec<_>>();
    add_projected_sections(&menu, target, &direct, command_ids, next_tag, marker);
    let mut submenu_names = items
        .iter()
        .filter_map(|item| item.submenu.as_deref())
        .collect::<Vec<_>>();
    submenu_names.sort_unstable();
    submenu_names.dedup();
    for submenu_name in submenu_names {
        if unsafe { menu.numberOfItems() } > 0 {
            menu.addItem(&NSMenuItem::separatorItem(marker));
        }
        let submenu = new_menu(submenu_name, marker);
        unsafe { submenu.setAutoenablesItems(false) };
        let submenu_items = items
            .iter()
            .filter(|item| item.submenu.as_deref() == Some(submenu_name))
            .collect::<Vec<_>>();
        add_projected_sections(
            &submenu,
            target,
            &submenu_items,
            command_ids,
            next_tag,
            marker,
        );
        add_submenu(&menu, submenu_name, &submenu, marker);
    }
    add_submenu(main_menu, label, &menu, marker);
    menu
}

fn add_projected_sections(
    menu: &NSMenu,
    target: &AnyObject,
    items: &[&NativeMenuItemProjection],
    command_ids: &mut HashMap<isize, String>,
    next_tag: &mut isize,
    marker: MainThreadMarker,
) {
    let mut previous_section = None;
    for item in items {
        if previous_section.is_some_and(|section| section != item.section) {
            menu.addItem(&NSMenuItem::separatorItem(marker));
        }
        add_projected_item(menu, target, item, command_ids, next_tag, marker);
        previous_section = Some(item.section);
    }
}

fn add_projected_item(
    menu: &NSMenu,
    target: &AnyObject,
    item: &NativeMenuItemProjection,
    command_ids: &mut HashMap<isize, String>,
    next_tag: &mut isize,
    marker: MainThreadMarker,
) {
    let key = item
        .shortcut
        .as_ref()
        .filter(|_| !item.shortcut_conflict)
        .and_then(native_key_equivalent)
        .unwrap_or_default();
    let native = new_item(
        &item.label,
        Some(sel!(performUltraTerminalCommand:)),
        &key,
        marker,
    );
    unsafe {
        native.setTarget(Some(target));
        native.setEnabled(item.enabled);
        native.setTag(*next_tag);
    }
    if let Some(shortcut) = item.shortcut.as_ref().filter(|_| !item.shortcut_conflict) {
        native.setKeyEquivalentModifierMask(native_modifier_flags(shortcut));
    }
    if let Some(checked) = item.checked {
        unsafe {
            native.setState(if checked {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }
    }
    command_ids.insert(*next_tag, item.command_id.clone());
    *next_tag = next_tag.saturating_add(1);
    menu.addItem(&native);
}

fn install_window_menu(main_menu: &NSMenu, application: &NSApplication, marker: MainThreadMarker) {
    let menu = new_menu("Window", marker);
    add_system_item(
        &menu,
        "Minimize",
        Some(sel!(performMiniaturize:)),
        "m",
        NSEventModifierFlags::NSEventModifierFlagCommand,
        marker,
    );
    add_system_item(
        &menu,
        "Zoom",
        Some(sel!(performZoom:)),
        "",
        NSEventModifierFlags::empty(),
        marker,
    );
    add_system_item(
        &menu,
        "Enter Full Screen",
        Some(sel!(toggleFullScreen:)),
        "f",
        NSEventModifierFlags::NSEventModifierFlagCommand
            | NSEventModifierFlags::NSEventModifierFlagControl,
        marker,
    );
    menu.addItem(&NSMenuItem::separatorItem(marker));
    add_system_item(
        &menu,
        "Bring All to Front",
        Some(sel!(arrangeInFront:)),
        "",
        NSEventModifierFlags::empty(),
        marker,
    );
    add_submenu(main_menu, "Window", &menu, marker);
    unsafe { application.setWindowsMenu(Some(&menu)) };
}

fn add_system_item(
    menu: &NSMenu,
    label: &str,
    action: Option<Sel>,
    key: &str,
    modifiers: NSEventModifierFlags,
    marker: MainThreadMarker,
) {
    let item = new_item(label, action, key, marker);
    item.setKeyEquivalentModifierMask(modifiers);
    menu.addItem(&item);
}

fn add_submenu(menu: &NSMenu, label: &str, submenu: &NSMenu, marker: MainThreadMarker) {
    let item = new_item(label, None, "", marker);
    item.setSubmenu(Some(submenu));
    menu.addItem(&item);
}

fn new_menu(label: &str, marker: MainThreadMarker) -> Retained<NSMenu> {
    let label = NSString::from_str(label);
    let menu: Retained<NSMenu> = unsafe { msg_send_id![NSMenu::class(), new] };
    let _ = marker;
    unsafe { menu.setTitle(&label) };
    menu
}

fn new_item(
    label: &str,
    action: Option<Sel>,
    key: &str,
    marker: MainThreadMarker,
) -> Retained<NSMenuItem> {
    let label = NSString::from_str(label);
    let key = NSString::from_str(key);
    let item: Retained<NSMenuItem> = unsafe { msg_send_id![NSMenuItem::class(), new] };
    let _ = marker;
    unsafe {
        item.setTitle(&label);
        item.setAction(action);
        item.setKeyEquivalent(&key);
    }
    item
}

fn native_key_equivalent(shortcut: &crate::persistence::ShortcutChordConfig) -> Option<String> {
    (!shortcut.key.starts_with("named:") && shortcut.key.chars().count() == 1)
        .then(|| shortcut.key.to_ascii_lowercase())
}

fn native_modifier_flags(
    shortcut: &crate::persistence::ShortcutChordConfig,
) -> NSEventModifierFlags {
    let mut flags = NSEventModifierFlags::empty();
    if shortcut.modifiers.command {
        flags |= NSEventModifierFlags::NSEventModifierFlagCommand;
    }
    if shortcut.modifiers.control {
        flags |= NSEventModifierFlags::NSEventModifierFlagControl;
    }
    if shortcut.modifiers.option {
        flags |= NSEventModifierFlags::NSEventModifierFlagOption;
    }
    if shortcut.modifiers.shift {
        flags |= NSEventModifierFlags::NSEventModifierFlagShift;
    }
    flags
}

fn write_native_menu_report(projection: &NativeMenuProjection) {
    let Some(path) = std::env::var_os("ULTRA_ICED_NATIVE_MENU_REPORT_PATH") else {
        return;
    };
    if let Ok(encoded) = serde_json::to_vec_pretty(projection) {
        let _ = fs::write(path, encoded);
    }
}

fn constrain_to_active_screen(ns_window: &NSWindow) -> Result<(), String> {
    let screen = if let Some(screen) = ns_window.screen() {
        screen
    } else {
        let marker = MainThreadMarker::new()
            .ok_or_else(|| "window frame restoration must run on the AppKit thread".to_owned())?;
        NSScreen::mainScreen(marker)
            .ok_or_else(|| "AppKit did not report an active display".to_owned())?
    };
    let frame = ns_window.frame();
    // SAFETY: AppKit owns both the live window and screen. This method only
    // computes a reachable frame using the display's visible work area.
    let constrained = unsafe { ns_window.constrainFrameRect_toScreen(frame, Some(&screen)) };
    if constrained != frame {
        ns_window.setFrame_display(constrained, true);
    }
    Ok(())
}

fn apply_to_window(ns_window: &NSWindow) -> Result<MacWindowChromeReport, String> {
    let content_view = ns_window
        .contentView()
        .ok_or_else(|| "the AppKit NSWindow has no content view".to_owned())?;
    let backing_scale = ns_window.backingScaleFactor().max(1.0);
    let fullscreen = ns_window
        .styleMask()
        .contains(NSWindowStyleMask::FullScreen);

    let button_roles = [
        ("close", NSWindowButton::NSWindowCloseButton),
        ("minimize", NSWindowButton::NSWindowMiniaturizeButton),
        ("zoom", NSWindowButton::NSWindowZoomButton),
    ];
    let mut buttons = Vec::with_capacity(button_roles.len());
    let close_button = ns_window
        .standardWindowButton(NSWindowButton::NSWindowCloseButton)
        .ok_or_else(|| "the native close button is unavailable".to_owned())?;
    // SAFETY: A standard window button is attached to an AppKit titlebar
    // view while the window is open.
    let close_parent = unsafe { close_button.superview() }
        .ok_or_else(|| "the native close button has no parent view".to_owned())?;
    let group_delta_x = TRAFFIC_LIGHT_CENTER_FROM_LEADING
        - center_from_window_leading(&close_parent, &content_view, close_button.frame());

    for (role, native_role) in button_roles {
        let button = ns_window
            .standardWindowButton(native_role)
            .ok_or_else(|| format!("the native {role} button is unavailable"))?;
        // SAFETY: A standard window button is attached to an AppKit titlebar
        // view while the window is open.
        let parent = unsafe { button.superview() }
            .ok_or_else(|| format!("the native {role} button has no parent view"))?;
        let frame_before = button.frame();
        let before_center = center_from_window_top(&parent, &content_view, frame_before);
        let before_leading = center_from_window_leading(&parent, &content_view, frame_before);
        let delta_from_top = TRAFFIC_LIGHT_CENTER_FROM_TOP - before_center;
        let direction = if parent.isFlipped() { 1.0 } else { -1.0 };
        let new_x = translated_group_x(frame_before.origin.x, group_delta_x, backing_scale);
        let new_y = snap(
            frame_before.origin.y + direction * delta_from_top,
            backing_scale,
        );

        // SAFETY: Only the origin of the native standard button is changed.
        // Its native size, relative group spacing, target, action, and
        // accessibility identity remain owned by AppKit.
        unsafe {
            button.setFrameOrigin(objc2_foundation::NSPoint::new(new_x, new_y));
        }

        let frame_after = button.frame();
        buttons.push(NativeButtonReport {
            role,
            before_center_from_top: before_center,
            after_center_from_top: center_from_window_top(&parent, &content_view, frame_after),
            before_center_from_leading: before_leading,
            after_center_from_leading: center_from_window_leading(
                &parent,
                &content_view,
                frame_after,
            ),
            frame_before: frame_before.into(),
            frame_after: frame_after.into(),
        });
    }

    // SAFETY: `windowNumber` is valid for a live NSWindow.
    let window_number = unsafe { ns_window.windowNumber() };
    Ok(MacWindowChromeReport {
        window_number,
        backing_scale,
        automatic_titlebar_drag_disabled: true,
        top_plane_height: TOP_PLANE_HEIGHT,
        target_center_from_top: TRAFFIC_LIGHT_CENTER_FROM_TOP,
        target_center_from_leading: TRAFFIC_LIGHT_CENTER_FROM_LEADING,
        corner_treatment: "system",
        fullscreen,
        buttons,
    })
}

fn install_window_observers(ns_window: &NSWindow) -> Result<bool, String> {
    // SAFETY: `windowNumber` is valid for a live NSWindow.
    let window_number = unsafe { ns_window.windowNumber() };
    if WINDOW_OBSERVERS.with(|observers| observers.borrow().contains_key(&window_number)) {
        return Ok(false);
    }

    let window_pointer = NonNull::from(ns_window);
    let resize_block: RcBlock<dyn Fn(NonNull<NSNotification>)> =
        RcBlock::new(move |_notification| {
            // SAFETY: The notification center filters this block to the exact
            // NSWindow object. It cannot post a resize notification for that
            // object after the window has been destroyed.
            let ns_window = unsafe { window_pointer.as_ref() };
            let _ = apply_to_window(ns_window);
        });
    let fullscreen_block: RcBlock<dyn Fn(NonNull<NSNotification>)> =
        RcBlock::new(move |_notification| {
            // SAFETY: The notification center filters this block to the live
            // NSWindow and invokes it on the AppKit thread.
            let ns_window = unsafe { window_pointer.as_ref() };
            let _ = constrain_to_active_screen(ns_window);
            let _ = apply_to_window(ns_window);
        });
    let close_block: RcBlock<dyn Fn(NonNull<NSNotification>)> =
        RcBlock::new(move |_notification| {
            let registered =
                WINDOW_OBSERVERS.with(|observers| observers.borrow_mut().remove(&window_number));
            if let Some(registered) = registered {
                // SAFETY: Both values are observer tokens returned by this
                // notification center.
                unsafe {
                    let center = NSNotificationCenter::defaultCenter();
                    center.removeObserver(&registered.resize);
                    center.removeObserver(&registered.exit_fullscreen);
                    center.removeObserver(&registered.close);
                }
            }
        });

    // SAFETY: AppKit posts both notifications on its window thread. A nil
    // operation queue requests synchronous delivery on that posting thread.
    let (resize, exit_fullscreen, close) = unsafe {
        let center = NSNotificationCenter::defaultCenter();
        (
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidResizeNotification),
                Some(ns_window),
                None,
                &resize_block,
            ),
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidExitFullScreenNotification),
                Some(ns_window),
                None,
                &fullscreen_block,
            ),
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowWillCloseNotification),
                Some(ns_window),
                None,
                &close_block,
            ),
        )
    };
    WINDOW_OBSERVERS.with(|observers| {
        observers.borrow_mut().insert(
            window_number,
            NativeWindowObservers {
                resize,
                exit_fullscreen,
                close,
            },
        );
    });
    Ok(true)
}

fn center_from_window_leading(parent: &NSView, content_view: &NSView, frame: NSRect) -> CGFloat {
    let content_rect = parent.convertRect_toView(frame, Some(content_view));
    content_rect.origin.x + content_rect.size.width / 2.0
}

impl MacWindowChromeReport {
    pub fn write_json(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "could not create native geometry directory {}: {error}",
                    parent.display()
                )
            })?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|error| format!("could not serialize native geometry: {error}"))?;
        fs::write(path, json).map_err(|error| {
            format!(
                "could not write native geometry report {}: {error}",
                path.display()
            )
        })
    }
}

fn center_from_window_top(parent: &NSView, content_view: &NSView, frame: NSRect) -> CGFloat {
    let content_rect = parent.convertRect_toView(frame, Some(content_view));
    let content_height = content_view.frame().size.height;
    let center_y = content_rect.origin.y + content_rect.size.height / 2.0;
    if content_view.isFlipped() {
        center_y
    } else {
        content_height - center_y
    }
}

fn snap(value: CGFloat, scale: CGFloat) -> CGFloat {
    (value * scale).round() / scale
}

fn translated_group_x(origin_x: CGFloat, delta_x: CGFloat, scale: CGFloat) -> CGFloat {
    snap(origin_x + delta_x, scale)
}

impl From<NSRect> for FrameReport {
    fn from(rect: NSRect) -> Self {
        Self {
            x: rect.origin.x,
            y: rect.origin.y,
            width: rect.size.width,
            height: rect.size.height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        NONDRAGGABLE_CONTENT_VIEW_CLASS, automatic_titlebar_drag_allowed, native_key_equivalent,
        snap, translated_group_x,
    };

    #[test]
    fn pixel_snaps_for_retina_and_non_retina_scales() {
        assert_eq!(snap(16.24, 1.0), 16.0);
        assert_eq!(snap(16.24, 2.0), 16.0);
        assert_eq!(snap(16.26, 2.0), 16.5);
    }

    #[test]
    fn horizontal_translation_preserves_native_button_spacing() {
        let close = translated_group_x(9.0, 7.0, 2.0);
        let minimize = translated_group_x(32.0, 7.0, 2.0);
        let zoom = translated_group_x(55.0, 7.0, 2.0);
        assert_eq!((close, minimize, zoom), (16.0, 39.0, 62.0));
        assert_eq!(minimize - close, 23.0);
        assert_eq!(zoom - minimize, 23.0);
    }

    #[test]
    fn appkit_key_equivalents_accept_single_logical_keys_only() {
        let shortcut = crate::persistence::ShortcutChordConfig {
            key: "p".to_owned(),
            modifiers: crate::persistence::ShortcutModifiersConfig::default(),
        };
        assert_eq!(native_key_equivalent(&shortcut).as_deref(), Some("p"));
        let named = crate::persistence::ShortcutChordConfig {
            key: "named:ArrowUp".to_owned(),
            modifiers: crate::persistence::ShortcutModifiersConfig::default(),
        };
        assert_eq!(native_key_equivalent(&named), None);
    }

    #[test]
    fn native_content_view_vetoes_automatic_titlebar_dragging() {
        assert!(!automatic_titlebar_drag_allowed());
        assert_eq!(
            NONDRAGGABLE_CONTENT_VIEW_CLASS,
            "UltraTerminalNonDraggableWinitView"
        );
    }
}

use crate::accessibility::{Action as AxAction, Control as AxControl};

#[derive(Default)]
struct AxState {
    controls: Vec<AxControl>,
    handles: Vec<usize>,
    generation: u64,
    window: isize,
}
thread_local! {
    static AX_VIEW: RefCell<Option<objc2::rc::Weak<NSView>>> = const { RefCell::new(None) };
    static AX: RefCell<AxState> = RefCell::new(AxState::default());
}

extern "C" fn press_control(sender: &AnyObject, _: Sel) -> Bool {
    let sent = AX.with(|cell| {
        let Ok(state) = cell.try_borrow() else {
            return false;
        };
        let Some(index) = state
            .handles
            .iter()
            .position(|handle| *handle == sender as *const _ as usize)
        else {
            return false;
        };
        native_menu_channel()
            .0
            .try_send(format!("ax/{}/{index}", state.generation))
            .is_ok()
    });
    Bool::new(sent)
}

pub fn accessibility_action(id: &str) -> Option<AxAction> {
    let (generation, index) = id.strip_prefix("ax/")?.split_once('/')?;
    AX.with_borrow(|state| {
        if generation.parse::<u64>().ok()? != state.generation {
            return None;
        }
        Some(
            state
                .controls
                .get(index.parse::<usize>().ok()?)?
                .action
                .clone(),
        )
    })
}

fn ax_button_class() -> Option<&'static AnyClass> {
    const NAME: &str = "UltraTerminalAccessibleButton";
    if let Some(class) = AnyClass::get(NAME) {
        return Some(class);
    }
    let mut builder = ClassBuilder::new(NAME, AnyClass::get("NSAccessibilityElement")?)?;
    // SAFETY: NSAccessibility's accessibilityPerformPress is a no-argument BOOL method.
    unsafe {
        builder.add_method(
            sel!(accessibilityPerformPress),
            press_control as extern "C" fn(_, _) -> _,
        );
    }
    Some(builder.register())
}

pub fn sync_accessibility(controls: &[AxControl]) {
    use objc2::msg_send;
    use objc2_foundation::{NSArray, NSPoint, NSSize};
    let Some(_) = MainThreadMarker::new() else {
        return;
    };
    let Some(view) = AX_VIEW.with_borrow(|slot| slot.as_ref()?.load()) else {
        return;
    };
    let Some(window) = view.window() else { return };
    // SAFETY: access to the registered window is on the AppKit thread.
    let number = unsafe { window.windowNumber() };
    if AX.with_borrow(|state| state.window == number && state.controls == controls) {
        return;
    }
    let Some(class) = ax_button_class() else {
        return;
    };
    let mut elements = Vec::new();
    let mut handles = Vec::new();
    for control in controls {
        let [x, y, w, h] = crate::native_caret::layer_frame(
            control.bounds,
            window.backingScaleFactor(),
            view.bounds().size.height,
            view.isFlipped(),
        );
        let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        let label = NSString::from_str(&control.label);
        // SAFETY: all objects are AppKit accessibility elements created on the
        // main thread. Frames use parent coordinates so moving the window is free.
        unsafe {
            let element: Retained<AnyObject> = msg_send_id![class, new];
            let _: () = msg_send![&*element, setAccessibilityElement: Bool::YES];
            let _: () = msg_send![&*element, setAccessibilityParent: &*view];
            let _: () =
                msg_send![&*element, setAccessibilityRole: &*NSString::from_str("AXButton")];
            let _: () = msg_send![&*element, setAccessibilityLabel: &*label];
            let _: () = msg_send![&*element, setAccessibilitySelected: Bool::new(control.selected)];
            let _: () = msg_send![&*element, setAccessibilityEnabled: Bool::YES];
            let _: () = msg_send![&*element, setAccessibilityFrameInParentSpace: rect];
            handles.push(&*element as *const _ as usize);
            elements.push(element);
        }
    }
    let children = NSArray::from_vec(elements);
    AX.with_borrow_mut(|state| {
        state.handles = handles;
        state.controls = controls.to_vec();
        state.generation += 1;
        state.window = number;
    });
    // SAFETY: NSView implements the NSAccessibility informal protocol.
    unsafe {
        let _: () = msg_send![&*view, setAccessibilityElement: Bool::YES];
        let _: () = msg_send![&*view, setAccessibilityRole: &*NSString::from_str("AXGroup")];
        let _: () = msg_send![&*view, setAccessibilityLabel: &*NSString::from_str("Workbench")];
        let _: () = msg_send![&*view, setAccessibilityChildren: &*children];
        if std::env::var_os("ULTRA_LATENCY_SAMPLES").is_some() {
            let actual: Option<Retained<NSArray<AnyObject>>> =
                msg_send_id![&*view, accessibilityChildren];
            let count = actual.as_ref().map_or(0, |array| array.len());
            eprintln!("ULTRA_AX children={count} expected={}", controls.len());
        }
    }
}
