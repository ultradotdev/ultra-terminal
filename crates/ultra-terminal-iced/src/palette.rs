use std::{
    path::PathBuf,
    sync::{OnceLock, RwLock},
};

use iced::widget::{
    button, checkbox, container, markdown, scrollable as scrollable_style, text_input,
};
use iced::{Background, Border, Color, Padding, Shadow, Theme};
use ultra_terminal_core::{Rgb, TerminalTheme};
use ultra_terminal_theme::{
    AgentPalette, ChromePalette, ControlPalette, DEFAULT_THEME_NAME, DiagnosticPalette,
    EditorPalette, ResolvedTheme, Rgba, StatePalette, ThemeLibrary, ThemeSpec, VcsPalette,
    WorkbenchPalette, contrast_ratio,
};

use crate::{
    font,
    ui::{
        metrics::{Metrics, Typography},
        primitives::{DrawerEdge, ElevationRole, SurfaceTone},
        workbench_shell::{BoundaryInteraction, ResizeBoundaryState},
    },
};

static RESOLVED: OnceLock<RwLock<ResolvedTheme>> = OnceLock::new();

pub fn initialize(config_theme: &str, theme_dir: &std::path::Path) -> Vec<String> {
    let (library, mut warnings) = ThemeLibrary::load(theme_dir);
    let requested = theme_argument().unwrap_or_else(|| config_theme.to_owned());
    let resolved = if PathBuf::from(&requested).is_file() {
        match ThemeLibrary::read_file(&PathBuf::from(&requested)) {
            Ok(spec) => spec.resolve(),
            Err(error) => {
                warnings.push(error.to_string());
                library
                    .resolve(DEFAULT_THEME_NAME)
                    .expect("default built-in theme")
            }
        }
    } else {
        library.resolve(&requested).unwrap_or_else(|| {
            warnings.push(format!(
                "unknown theme {requested:?}; using {DEFAULT_THEME_NAME}"
            ));
            library
                .resolve(DEFAULT_THEME_NAME)
                .expect("default built-in theme")
        })
    };
    if let Some(current) = RESOLVED.get() {
        if let Ok(mut current) = current.write() {
            *current = resolved;
        }
    } else {
        let _ = RESOLVED.set(RwLock::new(resolved));
    }
    warnings
}

fn theme_argument() -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--theme" {
            return args.next();
        }
    }
    None
}

#[cfg(test)]
thread_local! {
    static TEST_THEME: std::cell::Cell<Option<ResolvedTheme>> = const { std::cell::Cell::new(None) };
}

/// Runs `body` with `theme` as the active theme on this thread only, so
/// tests can style every built-in theme without racing on global state.
#[cfg(test)]
pub fn with_theme<T>(theme: ResolvedTheme, body: impl FnOnce() -> T) -> T {
    struct Restore(Option<ResolvedTheme>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_THEME.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(TEST_THEME.with(|cell| cell.replace(Some(theme))));
    body()
}

pub fn resolved() -> ResolvedTheme {
    #[cfg(test)]
    if let Some(theme) = TEST_THEME.with(std::cell::Cell::get) {
        return theme;
    }
    RESOLVED
        .get()
        .and_then(|resolved| resolved.read().ok().map(|resolved| *resolved))
        .unwrap_or_else(|| {
            ThemeLibrary::builtins()
                .resolve(DEFAULT_THEME_NAME)
                .unwrap()
        })
}

pub fn builtin_theme_names() -> Vec<String> {
    ThemeLibrary::builtins()
        .names()
        .map(str::to_owned)
        .collect()
}

pub fn theme_names(theme_dir: &std::path::Path) -> (Vec<String>, Vec<String>) {
    let (library, warnings) = ThemeLibrary::load(theme_dir);
    (library.names().map(str::to_owned).collect(), warnings)
}

pub fn custom_theme_names(theme_dir: &std::path::Path) -> Vec<String> {
    let builtins = builtin_theme_names();
    let (names, _) = theme_names(theme_dir);
    names
        .into_iter()
        .filter(|name| !builtins.contains(name))
        .collect()
}

pub fn set_builtin_theme(name: &str) -> Result<(), String> {
    let resolved = ThemeLibrary::builtins()
        .resolve(name)
        .ok_or_else(|| format!("Unknown built-in theme: {name}"))?;
    if let Some(current) = RESOLVED.get() {
        let mut current = current
            .write()
            .map_err(|_| "Theme state is unavailable.".to_owned())?;
        *current = resolved;
    } else {
        RESOLVED
            .set(RwLock::new(resolved))
            .map_err(|_| "Theme state is unavailable.".to_owned())?;
    }
    Ok(())
}

pub fn set_theme(name: &str, theme_dir: &std::path::Path) -> Result<(), String> {
    let (library, _) = ThemeLibrary::load(theme_dir);
    let resolved = library
        .resolve(name)
        .ok_or_else(|| format!("Unknown theme: {name}"))?;
    if let Some(current) = RESOLVED.get() {
        *current
            .write()
            .map_err(|_| "Theme state is unavailable.".to_owned())? = resolved;
    } else {
        RESOLVED
            .set(RwLock::new(resolved))
            .map_err(|_| "Theme state is unavailable.".to_owned())?;
    }
    Ok(())
}

pub fn theme_spec(name: &str, theme_dir: &std::path::Path) -> Result<ThemeSpec, String> {
    let (library, _) = ThemeLibrary::load(theme_dir);
    library
        .get(name)
        .cloned()
        .ok_or_else(|| format!("Unknown theme: {name}"))
}

pub fn builtin_theme_swatch(name: &str) -> Option<[Color; 5]> {
    let palette = ThemeLibrary::builtins().resolve(name)?.workbench_palette();
    Some([
        color(palette.surface_base),
        color(palette.surface_panel),
        color(palette.accent_primary),
        color(palette.accent_success),
        color(palette.accent_danger),
    ])
}

pub fn theme_swatch(name: &str, theme_dir: &std::path::Path) -> Option<[Color; 5]> {
    let (library, _) = ThemeLibrary::load(theme_dir);
    let palette = library.resolve(name)?.workbench_palette();
    Some([
        color(palette.surface_base),
        color(palette.surface_panel),
        color(palette.accent_primary),
        color(palette.accent_success),
        color(palette.accent_danger),
    ])
}

/// Iced's own theme, built from the resolved palette so that any widget left
/// on iced's default style still paints with this theme's colours. The
/// extended palette is filled from theme roles rather than iced's generator,
/// which would otherwise mix in colours of its own.
pub fn iced_theme() -> Theme {
    let theme = resolved();
    let w = theme.workbench;
    let c = theme.controls;
    let s = theme.state;
    let d = theme.diagnostics;
    let v = theme.vcs;
    let pair = |background: Rgba, text: Rgba| iced::theme::palette::Pair {
        color: color(background),
        text: color(text),
    };
    let palette = iced::theme::Palette {
        background: color(w.surface_base),
        text: color(w.text_primary),
        primary: color(w.accent_primary),
        success: color(w.accent_success),
        warning: color(w.accent_warning),
        danger: color(w.accent_danger),
    };
    let extended = iced::theme::palette::Extended {
        background: iced::theme::palette::Background {
            base: pair(w.surface_base, w.text_primary),
            weakest: pair(w.surface_chrome, w.text_primary),
            weaker: pair(w.surface_panel, w.text_primary),
            weak: pair(w.surface_raised, w.text_primary),
            neutral: pair(s.hover, s.on_hover),
            strong: pair(s.active, s.on_active),
            stronger: pair(w.border_subtle, w.text_primary),
            strongest: pair(w.border_strong, w.text_primary),
        },
        primary: iced::theme::palette::Primary {
            base: pair(c.button_primary_background, c.button_primary_foreground),
            weak: pair(c.button_selected_background, c.button_selected_foreground),
            strong: pair(
                c.button_primary_hover_background,
                c.button_primary_hover_foreground,
            ),
        },
        secondary: iced::theme::palette::Secondary {
            base: pair(c.button_background, c.button_foreground),
            weak: pair(w.surface_raised, w.text_secondary),
            strong: pair(c.button_hover_background, c.button_foreground),
        },
        success: iced::theme::palette::Success {
            base: pair(v.added_background, v.added_foreground),
            weak: pair(v.added_background, v.added_foreground),
            strong: pair(v.added_background, v.added_foreground),
        },
        warning: iced::theme::palette::Warning {
            base: pair(d.warning_background, d.warning_foreground),
            weak: pair(d.warning_background, d.warning_foreground),
            strong: pair(d.warning_background, d.warning_foreground),
        },
        danger: iced::theme::palette::Danger {
            base: pair(c.button_danger_background, c.button_danger_foreground),
            weak: pair(d.error_background, d.error_foreground),
            strong: pair(
                c.button_danger_hover_background,
                c.button_danger_hover_foreground,
            ),
        },
        is_dark: w.surface_base.luminance() < 128.0,
    };
    Theme::custom_with_fn(crate::product::NAME, palette, move |_| extended)
}

pub fn workbench() -> WorkbenchPalette {
    resolved().workbench_palette()
}

pub fn surface_tone(tone: SurfaceTone) -> Rgba {
    let roles = workbench();
    match tone {
        SurfaceTone::Base => roles.surface_base,
        SurfaceTone::Panel => roles.surface_panel,
        SurfaceTone::Chrome => roles.surface_chrome,
        SurfaceTone::Raised => roles.surface_raised,
        SurfaceTone::Menu => chrome().menu_background,
        SurfaceTone::Tooltip => chrome().tooltip_background,
        SurfaceTone::TabInactive => chrome().tab_inactive_background,
    }
}

pub fn editor() -> EditorPalette {
    resolved().editor_palette()
}

pub fn chrome() -> ChromePalette {
    resolved().chrome_palette()
}
pub fn controls() -> ControlPalette {
    resolved().control_palette()
}
pub fn states() -> StatePalette {
    resolved().state_palette()
}
pub fn diagnostics() -> DiagnosticPalette {
    resolved().diagnostic_palette()
}
pub fn vcs() -> VcsPalette {
    resolved().vcs_palette()
}
pub fn agents() -> AgentPalette {
    resolved().agent_palette()
}

pub fn markdown_settings() -> markdown::Settings {
    let roles = workbench();
    let style = markdown::Style {
        font: iced::Font::DEFAULT,
        inline_code_highlight: markdown::Highlight {
            background: color(roles.surface_raised).into(),
            border: Border {
                color: color(roles.border_subtle),
                width: Metrics::HAIRLINE,
                radius: Metrics::RADIUS_CONTROL.into(),
            },
        },
        inline_code_padding: Padding::from([1, 3]),
        inline_code_color: color(roles.text_primary),
        inline_code_font: font::terminal_font(),
        code_block_font: font::terminal_font(),
        link_color: color(states().link),
    };
    let mut settings = markdown::Settings::with_text_size(Typography::PRIMARY, style);
    settings.code_size = Typography::SECONDARY.into();
    settings.spacing = Metrics::SPACE_2.into();
    settings
}

pub fn terminal_theme() -> TerminalTheme {
    terminal_theme_with_focus(false)
}

pub fn terminal_theme_with_focus(focused: bool) -> TerminalTheme {
    let palette = resolved().terminal_palette();
    TerminalTheme {
        background: rgb(if focused {
            palette.background_focused
        } else {
            palette.background
        }),
        foreground: rgb(palette.foreground),
        cursor: rgb(palette.cursor),
        selection: rgb(palette.selection),
        normal: palette.ansi.map(rgb),
        bright: palette.brights.map(rgb),
        contrast_light: rgb(palette.contrast_light),
        contrast_dark: rgb(palette.contrast_dark),
    }
}

/// The one conversion from a resolved theme role to an iced colour. App code
/// gets every colour it paints through this function (see the colour
/// provenance test).
pub fn color(value: Rgba) -> Color {
    Color::from_rgba8(value.r, value.g, value.b, value.a as f32 / 255.0)
}

/// Theme role -> the native preview surface colour drawn behind web content.
pub fn preview_surface(value: Rgba) -> crate::preview::PreviewSurfaceColor {
    crate::preview::PreviewSurfaceColor {
        red: value.r,
        green: value.g,
        blue: value.b,
        alpha: value.a,
    }
}

pub fn text_muted() -> Color {
    color(workbench().text_muted)
}

pub fn status_text() -> Color {
    color(chrome().status_foreground)
}

pub fn git_added_text() -> Color {
    color(vcs().added_foreground)
}

pub fn git_removed_text() -> Color {
    color(vcs().removed_foreground)
}

pub fn git_hunk_text() -> Color {
    color(vcs().modified_foreground)
}

pub fn base(_: &Theme) -> container::Style {
    surface(workbench().surface_base)
}

pub fn workspace_gap(_: &Theme) -> container::Style {
    surface(workbench().surface_chrome)
}

pub fn mantle(_: &Theme) -> container::Style {
    surface(chrome().titlebar_background)
}

pub fn crust(_: &Theme) -> container::Style {
    let chrome = chrome();
    let mut style = surface(chrome.status_background);
    style.text_color = Some(color(chrome.status_foreground));
    style
}

pub fn diagnostic_warning_banner(_: &Theme) -> container::Style {
    let diagnostics = diagnostics();
    let mut style = surface(diagnostics.warning_background);
    style.text_color = Some(color(diagnostics.warning_foreground));
    style.border = Border {
        color: color(diagnostics.warning_foreground),
        width: Metrics::HAIRLINE,
        radius: 0.0.into(),
    };
    style
}

pub fn panel(_: &Theme) -> container::Style {
    surface(chrome().panel_background)
}

pub fn utility_body(focused: bool) -> container::Style {
    if focused {
        pane_body(true)
    } else {
        surface(chrome().sidebar_background)
    }
}

pub fn document_header(focused: bool) -> container::Style {
    if focused {
        pane_body(false)
    } else {
        surface(workbench().surface_chrome)
    }
}

pub fn pane_body(focused: bool) -> container::Style {
    let chrome = chrome();
    surface(if focused {
        chrome.pane_focused_background
    } else {
        chrome.pane_background
    })
}

pub fn exclusive_control_track(_: &Theme) -> container::Style {
    let controls = controls();
    let mut style = surface(controls.segmented_track_background);
    style.border = Border {
        radius: Metrics::RADIUS_CONTROL.into(),
        ..Border::default()
    };
    style
}

pub fn raised_panel(_: &Theme) -> container::Style {
    let chrome = chrome();
    let mut style = surface(chrome.dialog_background);
    style.border = Border {
        color: color(chrome.dialog_border),
        width: 1.0,
        radius: Metrics::RADIUS_OVERLAY.into(),
    };
    style.shadow = Shadow {
        color: color(chrome.shadow_dialog),
        offset: iced::Vector::new(0.0, 12.0),
        blur_radius: 36.0,
    };
    style
}

pub fn tab_drag_preview(_: &Theme) -> container::Style {
    let chrome = chrome();
    let mut style = surface(chrome.tab_drag_preview_background);
    style.border = Border {
        color: color(chrome.tab_drag_preview_border),
        width: 1.5,
        radius: Metrics::RADIUS_CONTROL.into(),
    };
    style.shadow = Shadow {
        color: color(chrome.shadow_popover),
        offset: iced::Vector::new(0.0, 8.0),
        blur_radius: 20.0,
    };
    style
}

pub fn tab_drag_origin(_: &Theme) -> container::Style {
    let roles = workbench();
    let mut style = surface(chrome().tab_hover_background);
    style.border = Border {
        color: color(roles.border_strong),
        width: 1.0,
        radius: Metrics::RADIUS_CONTROL.into(),
    };
    style
}

pub fn drawer_surface(edge: DrawerEdge) -> container::Style {
    // A drawer is the same utility surface projected above the workspace.
    // Elevation, rather than a different fill or perimeter, communicates that
    // its placement is temporary.
    let chrome = chrome();
    let mut style = surface(chrome.drawer_background);
    style.text_color = Some(color(chrome.drawer_foreground));
    style.border.color = color(chrome.drawer_border);
    style.shadow = Shadow {
        color: color(chrome.shadow_drawer),
        offset: iced::Vector::new(
            match edge {
                DrawerEdge::Leading => -2.0,
                DrawerEdge::Trailing => 2.0,
            },
            0.0,
        ),
        blur_radius: 8.0,
    };
    style
}

pub fn elevation_shadow(elevation: ElevationRole) -> Shadow {
    let chrome = chrome();
    match elevation {
        ElevationRole::Flat => Shadow::default(),
        ElevationRole::Tooltip => Shadow {
            color: color(chrome.shadow_tooltip),
            offset: iced::Vector::new(0.0, 3.0),
            blur_radius: 10.0,
        },
        ElevationRole::Drawer => Shadow {
            color: color(chrome.shadow_drawer),
            offset: iced::Vector::new(-2.0, 0.0),
            blur_radius: 8.0,
        },
        ElevationRole::Popover | ElevationRole::Toast => Shadow {
            color: color(if elevation == ElevationRole::Toast {
                chrome.shadow_toast
            } else {
                chrome.shadow_popover
            }),
            offset: iced::Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ElevationRole::Modal => Shadow {
            color: color(chrome.shadow_dialog),
            offset: iced::Vector::new(0.0, 12.0),
            blur_radius: 36.0,
        },
    }
}

pub fn swatch(swatch_color: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(swatch_color)),
        border: Border {
            color: color(workbench().border_subtle),
            width: Metrics::HAIRLINE,
            radius: 2.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn separator(_: &Theme) -> container::Style {
    surface(workbench().border_subtle)
}

pub fn boundary_style(interaction: BoundaryInteraction) -> fn(&Theme) -> container::Style {
    match interaction {
        BoundaryInteraction::Static => transparent,
        BoundaryInteraction::Resize { state, .. } => match state {
            ResizeBoundaryState::Dragging => resize_boundary_dragging,
            ResizeBoundaryState::Hovered => resize_boundary_hovered,
            ResizeBoundaryState::Idle | ResizeBoundaryState::Disabled => resize_boundary_idle,
        },
    }
}

pub fn resize_boundary_idle(theme: &Theme) -> container::Style {
    transparent(theme)
}

pub fn resize_boundary_hovered(_: &Theme) -> container::Style {
    surface(chrome().divider_active)
}

pub fn resize_boundary_dragging(_: &Theme) -> container::Style {
    surface(chrome().divider_active)
}

pub fn scrim(_: &Theme) -> container::Style {
    let mut style = surface(chrome().scrim);
    style.background = Some(Background::Color(color(chrome().scrim)));
    style
}

pub fn transparent(_: &Theme) -> container::Style {
    container::Style::default()
}

pub fn diff_added(_: &Theme) -> container::Style {
    surface(vcs().added_background)
}

pub fn diff_removed(_: &Theme) -> container::Style {
    surface(vcs().removed_background)
}

pub fn diff_hunk(_: &Theme) -> container::Style {
    surface(vcs().modified_background)
}

pub fn toast(_: &Theme) -> container::Style {
    let mut style = notice_surface(surface_tone(SurfaceTone::Tooltip));
    style.text_color = Some(color(chrome().tooltip_foreground));
    style
}

pub fn inline_info(_: &Theme) -> container::Style {
    notice_surface(chrome().toast_background)
}

pub fn inline_error(_: &Theme) -> container::Style {
    notice_surface(diagnostics().error_background)
}

fn notice_surface(background: Rgba) -> container::Style {
    let mut style = surface(background);
    style.text_color = Some(color(chrome().toast_foreground));
    style.border = Border {
        color: color(workbench().border_subtle),
        width: Metrics::HAIRLINE,
        radius: Metrics::RADIUS_OVERLAY.into(),
    };
    style.shadow = Shadow {
        color: color(chrome().shadow_toast),
        offset: iced::Vector::new(0.0, 8.0),
        blur_radius: 24.0,
    };
    style
}

fn surface(value: Rgba) -> container::Style {
    container::Style {
        text_color: Some(color(workbench().text_primary)),
        background: Some(Background::Color(color(value))),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

fn button_surface(
    status: button::Status,
    selected: bool,
    radius: f32,
    danger: bool,
) -> button::Style {
    let roles = workbench();
    let controls = controls();
    let background = match (selected, status) {
        (true, button::Status::Hovered) => {
            Some(color(controls.button_selected_hover_background).into())
        }
        (true, button::Status::Pressed) => {
            Some(color(controls.button_selected_pressed_background).into())
        }
        (false, button::Status::Hovered) => Some(color(controls.button_hover_background).into()),
        (false, button::Status::Pressed) => Some(color(controls.button_pressed_background).into()),
        (true, button::Status::Active | button::Status::Disabled) => {
            Some(color(controls.button_selected_background).into())
        }
        (false, button::Status::Disabled | button::Status::Active) => None,
    };
    button::Style {
        background,
        text_color: color(if danger {
            roles.accent_danger
        } else if status == button::Status::Disabled {
            controls.disabled_foreground
        } else if selected {
            match status {
                button::Status::Hovered => controls.button_selected_hover_foreground,
                button::Status::Pressed => controls.button_selected_pressed_foreground,
                button::Status::Active | button::Status::Disabled => {
                    controls.button_selected_foreground
                }
            }
        } else {
            controls.button_foreground
        }),
        border: Border {
            color: color(if selected {
                match status {
                    button::Status::Hovered => controls.button_selected_hover_border,
                    button::Status::Pressed => controls.button_selected_pressed_border,
                    button::Status::Active | button::Status::Disabled => {
                        controls.button_selected_border
                    }
                }
            } else if status == button::Status::Disabled {
                controls.disabled_border
            } else {
                controls.button_border
            }),
            width: 0.0,
            radius: radius.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn control_button(_: &Theme, status: button::Status) -> button::Style {
    button_surface(status, false, Metrics::RADIUS_CONTROL, false)
}

pub fn tab_icon_button(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = control_button(theme, status);
    if status == button::Status::Hovered {
        style.background = Some(color(chrome().tab_hover_background).into());
    }
    style
}

pub fn selected_control_button(_: &Theme, status: button::Status) -> button::Style {
    button_surface(status, true, Metrics::RADIUS_CONTROL, false)
}

pub fn primary_action_button(_: &Theme, status: button::Status) -> button::Style {
    let roles = controls();
    let (background, foreground, border) = match status {
        button::Status::Active => (
            roles.button_primary_background,
            roles.button_primary_foreground,
            roles.button_primary_border,
        ),
        button::Status::Hovered => (
            roles.button_primary_hover_background,
            roles.button_primary_hover_foreground,
            roles.button_primary_hover_border,
        ),
        button::Status::Pressed => (
            roles.button_primary_pressed_background,
            roles.button_primary_pressed_foreground,
            roles.button_primary_pressed_border,
        ),
        button::Status::Disabled => (
            roles.disabled_background,
            roles.disabled_foreground,
            roles.disabled_border,
        ),
    };
    button::Style {
        background: Some(color(background).into()),
        text_color: color(foreground),
        border: Border {
            color: color(border),
            width: 1.0,
            radius: Metrics::RADIUS_CONTROL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn danger_action_button(_: &Theme, status: button::Status) -> button::Style {
    let roles = controls();
    let (background, foreground, border) = match status {
        button::Status::Active => (
            roles.button_danger_background,
            roles.button_danger_foreground,
            roles.button_danger_border,
        ),
        button::Status::Hovered => (
            roles.button_danger_hover_background,
            roles.button_danger_hover_foreground,
            roles.button_danger_hover_border,
        ),
        button::Status::Pressed => (
            roles.button_danger_pressed_background,
            roles.button_danger_pressed_foreground,
            roles.button_danger_pressed_border,
        ),
        button::Status::Disabled => (
            roles.disabled_background,
            roles.disabled_foreground,
            roles.disabled_border,
        ),
    };
    button::Style {
        background: Some(color(background).into()),
        text_color: color(foreground),
        border: Border {
            color: color(border),
            width: 1.0,
            radius: Metrics::RADIUS_CONTROL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn checkbox_control(_: &Theme, status: checkbox::Status) -> checkbox::Style {
    let roles = controls();
    let (checked, disabled, hovered) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, false, true),
        checkbox::Status::Disabled { is_checked } => (is_checked, true, false),
    };
    checkbox::Style {
        background: Background::Color(color(if disabled {
            roles.disabled_background
        } else if checked {
            roles.checkbox_checked_background
        } else {
            roles.checkbox_background
        })),
        icon_color: color(if disabled {
            roles.disabled_foreground
        } else {
            roles.checkbox_checked_foreground
        }),
        border: Border {
            color: color(if disabled {
                roles.disabled_border
            } else if checked {
                roles.checkbox_checked_border
            } else if hovered {
                roles.input_border_hover
            } else {
                roles.checkbox_border
            }),
            width: 1.0,
            radius: Metrics::RADIUS_CONTROL.into(),
        },
        text_color: Some(color(if disabled {
            roles.disabled_foreground
        } else {
            roles.input_foreground
        })),
    }
}

pub fn preference_control_button(_: &Theme, status: button::Status) -> button::Style {
    let roles = workbench();
    let mut style = button_surface(status, false, Metrics::RADIUS_CONTROL, false);
    if style.background.is_none() {
        style.background = Some(color(controls().button_background).into());
    }
    style.border = Border {
        color: color(roles.border_subtle),
        width: 1.0,
        radius: Metrics::RADIUS_CONTROL.into(),
    };
    style
}

pub fn primary_preference_action_button(theme: &Theme, status: button::Status) -> button::Style {
    primary_action_button(theme, status)
}

const MIN_PREFERENCE_SEGMENT_STATE_CONTRAST: f32 = 3.0;
const MIN_PREFERENCE_SEGMENT_TEXT_CONTRAST: f32 = 4.5;

#[derive(Clone, Copy, Debug, PartialEq)]
struct PreferenceSegmentVisual {
    background: Rgba,
    text: Rgba,
    border: Rgba,
    border_width: f32,
}

fn contrast_floor(candidate: Rgba, backgrounds: &[Rgba]) -> f32 {
    backgrounds
        .iter()
        .map(|background| contrast_ratio(candidate, *background))
        .fold(f32::INFINITY, f32::min)
}

/// Keeps a custom theme's label legible by stepping it toward the theme's own
/// lightest or darkest ink. Built-in Ultra themes never need it (their
/// provenance test asserts this is a no-op for them).
fn ensure_contrast(preferred: Rgba, backgrounds: &[Rgba], minimum: f32) -> Rgba {
    if contrast_floor(preferred, backgrounds) >= minimum {
        return preferred;
    }

    let theme = resolved();
    let dark = theme.contrast_dark;
    let light = theme.contrast_light;
    let target = if contrast_floor(dark, backgrounds) >= contrast_floor(light, backgrounds) {
        dark
    } else {
        light
    };

    (1..=20)
        .map(|step| preferred.blend(target, step as f32 / 20.0))
        .find(|candidate| contrast_floor(*candidate, backgrounds) >= minimum)
        .unwrap_or(target)
}

fn preference_segment_visual(
    roles: ControlPalette,
    selected: bool,
    status: button::Status,
) -> PreferenceSegmentVisual {
    let background = if selected {
        match status {
            button::Status::Hovered => roles.segmented_active_hover_background,
            button::Status::Pressed => roles.segmented_active_pressed_background,
            button::Status::Active | button::Status::Disabled => roles.segmented_active_background,
        }
    } else {
        match status {
            button::Status::Active | button::Status::Disabled => roles.segmented_track_background,
            button::Status::Hovered => roles.button_hover_background,
            button::Status::Pressed => roles.button_pressed_background,
        }
    };
    let preferred_text = if status == button::Status::Disabled {
        roles.disabled_foreground
    } else if selected {
        match status {
            button::Status::Hovered => roles.segmented_active_hover_foreground,
            button::Status::Pressed => roles.segmented_active_pressed_foreground,
            button::Status::Active | button::Status::Disabled => roles.segmented_active_foreground,
        }
    } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        // Hover and press lift the segment onto a raised fill; the label
        // rises with it to full button ink.
        roles.button_foreground
    } else {
        roles.segmented_inactive_foreground
    };
    let text = if status == button::Status::Disabled {
        preferred_text
    } else {
        ensure_contrast(
            preferred_text,
            &[background],
            MIN_PREFERENCE_SEGMENT_TEXT_CONTRAST,
        )
    };
    let preferred_border = if selected {
        match status {
            button::Status::Hovered => roles.segmented_active_hover_border,
            button::Status::Pressed => roles.segmented_active_pressed_border,
            button::Status::Active | button::Status::Disabled => roles.segmented_active_border,
        }
    } else {
        roles.segmented_track_border
    };
    let unselected_background = match status {
        button::Status::Active | button::Status::Disabled => roles.segmented_track_background,
        button::Status::Hovered => roles.button_hover_background,
        button::Status::Pressed => roles.button_pressed_background,
    };
    let border = if selected {
        ensure_contrast(
            preferred_border,
            &[background, unselected_background],
            MIN_PREFERENCE_SEGMENT_STATE_CONTRAST,
        )
    } else {
        preferred_border
    };

    PreferenceSegmentVisual {
        background,
        text,
        border,
        border_width: if selected { 1.5 } else { 1.0 },
    }
}

fn preference_segment_style(
    roles: ControlPalette,
    selected: bool,
    status: button::Status,
) -> button::Style {
    let visual = preference_segment_visual(roles, selected, status);
    button::Style {
        background: Some(color(visual.background).into()),
        text_color: color(visual.text),
        border: Border {
            color: color(visual.border),
            width: visual.border_width,
            radius: Metrics::RADIUS_CONTROL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Ultra Terminal's built-in and custom theme state lives in the resolved
/// palette, not in iced's renderer theme. Resolve that palette for every
/// style evaluation so live theme changes remain authoritative.
pub fn preference_segment_button(_: &Theme, status: button::Status) -> button::Style {
    preference_segment_style(controls(), false, status)
}

pub fn selected_preference_segment_button(_: &Theme, status: button::Status) -> button::Style {
    preference_segment_style(controls(), true, status)
}

pub fn danger_preference_control_button(theme: &Theme, status: button::Status) -> button::Style {
    danger_action_button(theme, status)
}

pub fn menu_button(_: &Theme, status: button::Status, open: bool, focused: bool) -> button::Style {
    let roles = controls();
    let background = match status {
        button::Status::Pressed => Some(color(roles.button_pressed_background)),
        button::Status::Hovered => Some(color(roles.button_hover_background)),
        button::Status::Active if open => Some(color(roles.button_selected_hover_background)),
        button::Status::Active if focused => Some(color(roles.button_hover_background)),
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background: background.map(Background::Color),
        text_color: color(if status == button::Status::Disabled {
            roles.disabled_foreground
        } else if open {
            roles.button_selected_foreground
        } else {
            roles.button_foreground
        }),
        border: Border {
            color: color(if open {
                roles.button_selected_border
            } else {
                roles.button_border
            }),
            width: 0.0,
            radius: Metrics::RADIUS_CONTROL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn status_menu_button(
    _: &Theme,
    status: button::Status,
    open: bool,
    focused: bool,
) -> button::Style {
    let chrome = chrome();
    let mode = open || focused;
    let (background, foreground, border, border_width) = match status {
        button::Status::Disabled => (None, chrome.status_foreground, chrome.status_border, 0.0),
        button::Status::Hovered => (
            Some(chrome.status_item_hover_background),
            chrome.status_item_hover_foreground,
            chrome.status_border,
            0.0,
        ),
        button::Status::Pressed => (
            Some(chrome.status_mode_background),
            chrome.status_mode_foreground,
            chrome.status_mode_border,
            1.0,
        ),
        button::Status::Active if mode => (
            Some(chrome.status_mode_background),
            chrome.status_mode_foreground,
            chrome.status_mode_border,
            1.0,
        ),
        button::Status::Active => (None, chrome.status_foreground, chrome.status_border, 0.0),
    };
    button::Style {
        background: background.map(|value| color(value).into()),
        text_color: color(foreground),
        border: Border {
            color: color(border),
            width: border_width,
            radius: Metrics::RADIUS_CONTROL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn toggled_control_button(_: &Theme, status: button::Status) -> button::Style {
    let roles = controls();
    let (background, foreground, border) = match status {
        button::Status::Hovered => (
            roles.button_selected_hover_background,
            roles.button_selected_hover_foreground,
            roles.button_selected_hover_border,
        ),
        button::Status::Pressed => (
            roles.button_selected_pressed_background,
            roles.button_selected_pressed_foreground,
            roles.button_selected_pressed_border,
        ),
        button::Status::Active | button::Status::Disabled => (
            roles.button_selected_background,
            if status == button::Status::Disabled {
                roles.disabled_foreground
            } else {
                roles.button_selected_foreground
            },
            roles.button_selected_border,
        ),
    };
    button::Style {
        background: Some(color(background).into()),
        text_color: color(foreground),
        border: Border {
            color: color(border),
            width: 0.0,
            radius: Metrics::RADIUS_CONTROL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn animated_toggle_button(
    theme: &Theme,
    status: button::Status,
    progress: f32,
) -> button::Style {
    let progress = progress.clamp(0.0, 1.0);
    if progress <= f32::EPSILON {
        return control_button(theme, status);
    }
    if (1.0 - progress) <= f32::EPSILON {
        return toggled_control_button(theme, status);
    }

    let off = control_button(theme, status);
    let on = toggled_control_button(theme, status);
    button::Style {
        background: blend_background(off.background, on.background, progress),
        text_color: blend_color(off.text_color, on.text_color, progress),
        border: off.border,
        shadow: off.shadow,
        snap: off.snap,
    }
}

fn blend_background(
    base: Option<Background>,
    accent: Option<Background>,
    amount: f32,
) -> Option<Background> {
    match (base, accent) {
        (None, None) => None,
        (Some(base), None) => Some(base.scale_alpha(1.0 - amount)),
        (None, Some(accent)) => Some(accent.scale_alpha(amount)),
        (Some(Background::Color(base)), Some(Background::Color(accent))) => {
            Some(Background::Color(blend_color(base, accent, amount)))
        }
        (Some(base), Some(accent)) => Some(if amount < 0.5 { base } else { accent }),
    }
}

/// Interpolates between two styles' colours while a toggle animates. Both
/// endpoints are exact theme roles; the frames in between exist only during
/// the transition (the colour provenance test allows this one function).
fn blend_color(base: Color, accent: Color, amount: f32) -> Color {
    let amount = amount.clamp(0.0, 1.0);
    Color {
        r: base.r + (accent.r - base.r) * amount,
        g: base.g + (accent.g - base.g) * amount,
        b: base.b + (accent.b - base.b) * amount,
        a: base.a + (accent.a - base.a) * amount,
    }
}

pub fn danger_control_button(theme: &Theme, status: button::Status) -> button::Style {
    danger_action_button(theme, status)
}

pub fn structural_button(_: &Theme, status: button::Status) -> button::Style {
    button_surface(status, false, 0.0, false)
}

pub fn selected_structural_button(_: &Theme, status: button::Status) -> button::Style {
    button_surface(status, true, 0.0, false)
}

pub fn command_palette_row(
    _: &Theme,
    status: button::Status,
    keyboard_selected: bool,
) -> button::Style {
    let roles = workbench();
    let background = if keyboard_selected {
        controls().button_selected_background
    } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        states().hover
    } else {
        return button_surface(status, false, 0.0, false);
    };
    button::Style {
        background: Some(color(background).into()),
        text_color: color(if status == button::Status::Disabled {
            roles.text_muted
        } else {
            roles.text_primary
        }),
        border: Border {
            color: color(if keyboard_selected {
                roles.accent_primary
            } else {
                roles.border_subtle
            }),
            width: if keyboard_selected { 1.0 } else { 0.0 },
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn section_header_button(_: &Theme, status: button::Status) -> button::Style {
    let roles = workbench();
    let state = states();
    let background = match status {
        button::Status::Hovered => state.hover,
        button::Status::Pressed => state.active,
        button::Status::Active | button::Status::Disabled => roles.surface_raised,
    };
    button::Style {
        background: Some(Background::Color(color(background))),
        text_color: color(if status == button::Status::Disabled {
            roles.text_muted
        } else {
            roles.text_primary
        }),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn focused_structural_button(_: &Theme, status: button::Status) -> button::Style {
    let roles = workbench();
    let selected = controls();
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => {
            selected.button_selected_hover_background
        }
        button::Status::Active | button::Status::Disabled => selected.button_selected_background,
    };
    button::Style {
        background: Some(color(background).into()),
        text_color: color(if status == button::Status::Disabled {
            roles.text_muted
        } else {
            roles.text_primary
        }),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn transparent_structural_button(_: &Theme, status: button::Status) -> button::Style {
    let roles = workbench();
    button::Style {
        background: None,
        text_color: color(if status == button::Status::Disabled {
            roles.text_muted
        } else {
            roles.text_primary
        }),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn embedded_action_button(_: &Theme, status: button::Status, open: bool) -> button::Style {
    let roles = workbench();
    // Embedded actions sit inside a row that already shows hover or
    // selection, so their own feedback is one step up the state ladder.
    let state = states();
    // Some palettes reuse the selected row fill for both action states.
    let distinct = |fill| {
        if fill == roles.surface_selected || fill == roles.surface_hover {
            roles.border_strong
        } else {
            fill
        }
    };
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => Some(distinct(state.active)),
        button::Status::Active | button::Status::Disabled if open => {
            Some(distinct(controls().button_selected_background))
        }
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background: background.map(|value| Background::Color(color(value))),
        text_color: color(if status == button::Status::Disabled {
            roles.text_muted
        } else if open || matches!(status, button::Status::Hovered | button::Status::Pressed) {
            roles.text_primary
        } else {
            roles.text_secondary
        }),
        border: Border {
            radius: Metrics::RADIUS_CONTROL.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn danger_embedded_action_button(
    _: &Theme,
    status: button::Status,
    open: bool,
) -> button::Style {
    let roles = workbench();
    let danger = controls();
    let background = match status {
        button::Status::Hovered => Some(danger.button_danger_hover_background),
        button::Status::Pressed => Some(danger.button_danger_pressed_background),
        button::Status::Active | button::Status::Disabled if open => {
            Some(danger.button_danger_background)
        }
        button::Status::Active | button::Status::Disabled => None,
    };
    button::Style {
        background: background.map(|value| Background::Color(color(value))),
        text_color: color(if status == button::Status::Disabled {
            roles.text_muted
        } else {
            roles.accent_danger
        }),
        border: Border {
            radius: Metrics::RADIUS_CONTROL.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn danger_structural_button(_: &Theme, status: button::Status) -> button::Style {
    button_surface(status, false, 0.0, true)
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let roles = controls();
    text_input::Style {
        background: Background::Color(color(roles.input_background)),
        border: Border {
            color: color(if matches!(status, text_input::Status::Focused { .. }) {
                roles.input_border_focused
            } else if matches!(status, text_input::Status::Hovered) {
                roles.input_border_hover
            } else {
                roles.input_border
            }),
            width: 1.0,
            radius: Metrics::RADIUS_CONTROL.into(),
        },
        icon: color(roles.input_placeholder),
        placeholder: color(roles.input_placeholder),
        value: color(roles.input_foreground),
        selection: color(states().text_selection),
    }
}

pub fn file_filter(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = input(theme, status);
    if !matches!(status, text_input::Status::Focused { .. }) {
        style.border.width = 0.0;
        style.background = color(workbench().surface_base).into();
    }
    // Keep the field name available to text operations while the icon labels it visually.
    if let Background::Color(fill) = style.background {
        style.placeholder = fill;
    }
    style
}

pub fn text_editor_input(
    _: &Theme,
    status: iced::widget::text_editor::Status,
) -> iced::widget::text_editor::Style {
    let roles = controls();
    iced::widget::text_editor::Style {
        background: Background::Color(color(roles.input_background)),
        border: Border {
            color: color(
                if matches!(status, iced::widget::text_editor::Status::Focused { .. }) {
                    roles.input_border_focused
                } else {
                    roles.input_border
                },
            ),
            width: 1.0,
            radius: Metrics::RADIUS_CONTROL.into(),
        },
        placeholder: color(roles.input_placeholder),
        value: color(roles.input_foreground),
        selection: color(states().text_selection),
    }
}

pub fn scrollable(_: &Theme, status: scrollable_style::Status) -> scrollable_style::Style {
    let chrome = chrome();
    let thumb = match status {
        scrollable_style::Status::Dragged { .. } => chrome.scrollbar_thumb_active,
        scrollable_style::Status::Hovered { .. } => chrome.scrollbar_thumb_hover,
        scrollable_style::Status::Active { .. } => chrome.scrollbar_thumb,
    };
    let rail = scrollable_style::Rail {
        background: Some(Background::Color(color(chrome.scrollbar_track))),
        border: Border::default(),
        scroller: scrollable_style::Scroller {
            background: Background::Color(color(thumb)),
            border: Border {
                radius: Metrics::RADIUS_CONTROL.into(),
                ..Border::default()
            },
        },
    };
    scrollable_style::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: Some(Background::Color(color(chrome.scrollbar_track))),
        auto_scroll: scrollable_style::AutoScroll {
            background: Background::Color(color(chrome.popover_background)),
            border: Border {
                color: color(chrome.popover_border),
                width: 1.0,
                radius: Metrics::RADIUS_CONTROL.into(),
            },
            shadow: Shadow {
                color: color(chrome.shadow_popover),
                offset: iced::Vector::ZERO,
                blur_radius: 8.0,
            },
            icon: color(chrome.popover_foreground),
        },
    }
}

fn rgb(color: Rgba) -> Rgb {
    Rgb(color.r, color.g, color.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "ultra-themes")]
    use ultra_terminal_theme::UltraPalette;

    /// Colours gathered from styles, labelled by where they came from.
    #[derive(Default)]
    struct Painted(Vec<(String, Color)>);

    impl Painted {
        fn add(&mut self, label: impl Into<String>, color: Color) {
            self.0.push((label.into(), color));
        }
        fn background(&mut self, label: &str, background: Option<Background>) {
            if let Some(Background::Color(color)) = background {
                self.add(format!("{label}.background"), color);
            }
        }
        fn border(&mut self, label: &str, border: Border) {
            self.add(format!("{label}.border"), border.color);
        }
        fn shadow(&mut self, label: &str, shadow: Shadow) {
            self.add(format!("{label}.shadow"), shadow.color);
        }
        fn container(&mut self, label: &str, style: container::Style) {
            self.background(label, style.background);
            self.border(label, style.border);
            self.shadow(label, style.shadow);
            if let Some(text) = style.text_color {
                self.add(format!("{label}.text"), text);
            }
        }
        fn button(&mut self, label: &str, style: button::Style) {
            self.background(label, style.background);
            self.border(label, style.border);
            self.shadow(label, style.shadow);
            self.add(format!("{label}.text"), style.text_color);
        }
    }

    const BUTTON_STATUSES: [button::Status; 4] = [
        button::Status::Active,
        button::Status::Hovered,
        button::Status::Pressed,
        button::Status::Disabled,
    ];

    /// Renders every style this module exposes, in every state, with the
    /// active theme.
    fn paint_every_style() -> Painted {
        let theme = iced_theme();
        let mut painted = Painted::default();
        let containers: [(&str, fn(&Theme) -> container::Style); 22] = [
            ("base", base),
            ("mantle", mantle),
            ("workspace_gap", workspace_gap),
            ("crust", crust),
            ("utility_body", |_| utility_body(false)),
            ("diagnostic_warning_banner", diagnostic_warning_banner),
            ("panel", panel),
            ("exclusive_control_track", exclusive_control_track),
            ("raised_panel", raised_panel),
            ("tab_drag_preview", tab_drag_preview),
            ("tab_drag_origin", tab_drag_origin),
            ("separator", separator),
            ("resize_boundary_idle", resize_boundary_idle),
            ("resize_boundary_hovered", resize_boundary_hovered),
            ("resize_boundary_dragging", resize_boundary_dragging),
            ("scrim", scrim),
            ("diff_added", diff_added),
            ("diff_removed", diff_removed),
            ("diff_hunk", diff_hunk),
            ("toast", toast),
            ("inline_info", inline_info),
            ("inline_error", inline_error),
        ];
        for (label, style) in containers {
            painted.container(label, style(&theme));
        }
        let transparent_style = transparent(&theme);
        assert_eq!(transparent_style.background, None);
        for focused in [false, true] {
            painted.container(&format!("pane_body({focused})"), pane_body(focused));
        }
        for edge in [DrawerEdge::Leading, DrawerEdge::Trailing] {
            painted.container(&format!("drawer_surface({edge:?})"), drawer_surface(edge));
        }
        for elevation in [
            ElevationRole::Flat,
            ElevationRole::Tooltip,
            ElevationRole::Drawer,
            ElevationRole::Popover,
            ElevationRole::Modal,
            ElevationRole::Toast,
        ] {
            painted.shadow(&format!("{elevation:?}"), elevation_shadow(elevation));
        }
        for tone in [
            SurfaceTone::Base,
            SurfaceTone::Panel,
            SurfaceTone::Chrome,
            SurfaceTone::Raised,
            SurfaceTone::Menu,
            SurfaceTone::Tooltip,
            SurfaceTone::TabInactive,
        ] {
            painted.add(format!("surface_tone({tone:?})"), color(surface_tone(tone)));
        }
        let swatch_style = swatch(color(workbench().accent_primary));
        painted.container("swatch", swatch_style);

        let buttons: [(&str, fn(&Theme, button::Status) -> button::Style); 19] = [
            ("control_button", control_button),
            ("tab_icon_button", tab_icon_button),
            ("selected_control_button", selected_control_button),
            ("primary_action_button", primary_action_button),
            ("danger_action_button", danger_action_button),
            ("preference_control_button", preference_control_button),
            (
                "primary_preference_action_button",
                primary_preference_action_button,
            ),
            ("preference_segment_button", preference_segment_button),
            (
                "selected_preference_segment_button",
                selected_preference_segment_button,
            ),
            (
                "danger_preference_control_button",
                danger_preference_control_button,
            ),
            ("toggled_control_button", toggled_control_button),
            ("danger_control_button", danger_control_button),
            ("structural_button", structural_button),
            ("selected_structural_button", selected_structural_button),
            ("section_header_button", section_header_button),
            ("focused_structural_button", focused_structural_button),
            (
                "transparent_structural_button",
                transparent_structural_button,
            ),
            ("danger_structural_button", danger_structural_button),
            ("animated_toggle_button(0)", |theme, status| {
                animated_toggle_button(theme, status, 0.0)
            }),
        ];
        for status in BUTTON_STATUSES {
            for (label, style) in buttons {
                painted.button(&format!("{label}({status:?})"), style(&theme, status));
            }
            painted.button(
                &format!("animated_toggle_button(1, {status:?})"),
                animated_toggle_button(&theme, status, 1.0),
            );
            for flag in [false, true] {
                painted.button(
                    &format!("command_palette_row({status:?}, {flag})"),
                    command_palette_row(&theme, status, flag),
                );
                painted.button(
                    &format!("embedded_action_button({status:?}, {flag})"),
                    embedded_action_button(&theme, status, flag),
                );
                painted.button(
                    &format!("danger_embedded_action_button({status:?}, {flag})"),
                    danger_embedded_action_button(&theme, status, flag),
                );
                for focused in [false, true] {
                    painted.button(
                        &format!("menu_button({status:?}, {flag}, {focused})"),
                        menu_button(&theme, status, flag, focused),
                    );
                    painted.button(
                        &format!("status_menu_button({status:?}, {flag}, {focused})"),
                        status_menu_button(&theme, status, flag, focused),
                    );
                }
            }
        }
        for is_checked in [false, true] {
            for status in [
                checkbox::Status::Active { is_checked },
                checkbox::Status::Hovered { is_checked },
                checkbox::Status::Disabled { is_checked },
            ] {
                let style = checkbox_control(&theme, status);
                let label = format!("checkbox({status:?})");
                painted.background(&label, Some(style.background));
                painted.border(&label, style.border);
                painted.add(format!("{label}.icon"), style.icon_color);
                if let Some(text) = style.text_color {
                    painted.add(format!("{label}.text"), text);
                }
            }
        }
        for status in [
            text_input::Status::Active,
            text_input::Status::Hovered,
            text_input::Status::Focused { is_hovered: false },
            text_input::Status::Disabled,
        ] {
            let style = input(&theme, status);
            let label = format!("input({status:?})");
            painted.background(&label, Some(style.background));
            painted.border(&label, style.border);
            painted.add(format!("{label}.icon"), style.icon);
            painted.add(format!("{label}.placeholder"), style.placeholder);
            painted.add(format!("{label}.value"), style.value);
            painted.add(format!("{label}.selection"), style.selection);
        }
        for status in [
            iced::widget::text_editor::Status::Active,
            iced::widget::text_editor::Status::Hovered,
            iced::widget::text_editor::Status::Focused { is_hovered: true },
            iced::widget::text_editor::Status::Disabled,
        ] {
            let style = text_editor_input(&theme, status);
            let label = format!("text_editor_input({status:?})");
            painted.background(&label, Some(style.background));
            painted.border(&label, style.border);
            painted.add(format!("{label}.placeholder"), style.placeholder);
            painted.add(format!("{label}.value"), style.value);
            painted.add(format!("{label}.selection"), style.selection);
        }
        for status in [
            scrollable_style::Status::Active {
                is_horizontal_scrollbar_disabled: false,
                is_vertical_scrollbar_disabled: false,
            },
            scrollable_style::Status::Hovered {
                is_horizontal_scrollbar_hovered: true,
                is_vertical_scrollbar_hovered: true,
                is_horizontal_scrollbar_disabled: false,
                is_vertical_scrollbar_disabled: false,
            },
            scrollable_style::Status::Dragged {
                is_horizontal_scrollbar_dragged: true,
                is_vertical_scrollbar_dragged: true,
                is_horizontal_scrollbar_disabled: false,
                is_vertical_scrollbar_disabled: false,
            },
        ] {
            let style = scrollable(&theme, status);
            let label = format!("scrollable({status:?})");
            painted.container(&label, style.container);
            for rail in [style.vertical_rail, style.horizontal_rail] {
                painted.background(&label, rail.background);
                painted.border(&label, rail.border);
                painted.background(&label, Some(rail.scroller.background));
                painted.border(&label, rail.scroller.border);
            }
            painted.background(&label, style.gap);
            painted.background(&label, Some(style.auto_scroll.background));
            painted.border(&label, style.auto_scroll.border);
            painted.shadow(&label, style.auto_scroll.shadow);
            painted.add(format!("{label}.auto_scroll.icon"), style.auto_scroll.icon);
        }
        let markdown = markdown_settings().style;
        painted.background(
            "markdown.code",
            Some(markdown.inline_code_highlight.background),
        );
        painted.border("markdown.code", markdown.inline_code_highlight.border);
        painted.add("markdown.code.text", markdown.inline_code_color);
        painted.add("markdown.link", markdown.link_color);
        for (label, value) in [
            ("text_muted", text_muted()),
            ("status_text", status_text()),
            ("git_added_text", git_added_text()),
            ("git_removed_text", git_removed_text()),
            ("git_hunk_text", git_hunk_text()),
        ] {
            painted.add(label, value);
        }

        let iced_palette = theme.palette();
        for (label, value) in [
            ("iced.background", iced_palette.background),
            ("iced.text", iced_palette.text),
            ("iced.primary", iced_palette.primary),
            ("iced.success", iced_palette.success),
            ("iced.warning", iced_palette.warning),
            ("iced.danger", iced_palette.danger),
        ] {
            painted.add(label, value);
        }
        let extended = theme.extended_palette();
        let b = extended.background;
        for (label, pair) in [
            ("background.base", b.base),
            ("background.weakest", b.weakest),
            ("background.weaker", b.weaker),
            ("background.weak", b.weak),
            ("background.neutral", b.neutral),
            ("background.strong", b.strong),
            ("background.stronger", b.stronger),
            ("background.strongest", b.strongest),
            ("primary.base", extended.primary.base),
            ("primary.weak", extended.primary.weak),
            ("primary.strong", extended.primary.strong),
            ("secondary.base", extended.secondary.base),
            ("secondary.weak", extended.secondary.weak),
            ("secondary.strong", extended.secondary.strong),
            ("success.base", extended.success.base),
            ("success.weak", extended.success.weak),
            ("success.strong", extended.success.strong),
            ("warning.base", extended.warning.base),
            ("warning.weak", extended.warning.weak),
            ("warning.strong", extended.warning.strong),
            ("danger.base", extended.danger.base),
            ("danger.weak", extended.danger.weak),
            ("danger.strong", extended.danger.strong),
        ] {
            painted.add(format!("iced.{label}.color"), pair.color);
            painted.add(format!("iced.{label}.text"), pair.text);
        }
        for focused in [false, true] {
            let terminal = terminal_theme_with_focus(focused);
            let to_color = |value: Rgb| Color::from_rgb8(value.0, value.1, value.2);
            for (label, value) in [
                ("background", terminal.background),
                ("foreground", terminal.foreground),
                ("cursor", terminal.cursor),
                ("selection", terminal.selection),
                ("contrast_light", terminal.contrast_light),
                ("contrast_dark", terminal.contrast_dark),
            ] {
                painted.add(format!("terminal({focused}).{label}"), to_color(value));
            }
            for (index, value) in terminal.normal.iter().chain(&terminal.bright).enumerate() {
                painted.add(format!("terminal({focused}).ansi{index}"), to_color(*value));
            }
        }
        painted
    }

    #[test]
    fn file_chrome_preserves_focus_without_idle_rules() {
        for palette in ultra_terminal_theme::builtin_themes() {
            with_theme(palette.resolve(), || {
                for focused in [false, true] {
                    let header = document_header(focused);
                    assert_eq!(header.border.width, 0.0);
                    assert_ne!(header.background, pane_body(focused).background);
                }
                for status in [text_input::Status::Active, text_input::Status::Hovered] {
                    let field = file_filter(&Theme::Dark, status);
                    assert_eq!(field.border.width, 0.0);
                    assert_ne!(Some(field.background), utility_body(false).background);
                    assert_ne!(field.icon, field.placeholder);
                }
                let focused = text_input::Status::Focused { is_hovered: false };
                assert_eq!(
                    file_filter(&Theme::Dark, focused).border,
                    input(&Theme::Dark, focused).border
                );
            });
        }
    }

    #[test]
    fn toast_uses_tooltip_colors_and_preserves_inline_error_treatment() {
        for palette in ultra_terminal_theme::builtin_themes() {
            with_theme(palette.resolve(), || {
                let style = toast(&Theme::Dark);
                assert_eq!(
                    style.background,
                    Some(color(chrome().tooltip_background).into())
                );
                assert_eq!(style.text_color, Some(color(chrome().tooltip_foreground)));
                assert_eq!(style.border.color, color(workbench().border_subtle));
                assert_ne!(
                    inline_error(&Theme::Dark).background,
                    inline_info(&Theme::Dark).background
                );
            });
        }
    }

    #[test]
    fn idle_splits_are_clear_and_tab_icons_follow_tab_hover() {
        let theme = Theme::Dark;
        for palette in ultra_terminal_theme::builtin_themes() {
            with_theme(palette.resolve(), || {
                let fixed = boundary_style(BoundaryInteraction::Static)(&theme);
                let handle = boundary_style(BoundaryInteraction::Resize {
                    hit_thickness: Metrics::RESIZE_BOUNDARY_HIT,
                    state: ResizeBoundaryState::Idle,
                })(&theme);
                assert_eq!(fixed.background, transparent(&theme).background);
                assert_eq!(handle.background, None);
                assert_ne!(
                    handle.background,
                    resize_boundary_hovered(&theme).background
                );
                assert_eq!(
                    tab_icon_button(&theme, button::Status::Hovered).background,
                    Some(color(chrome().tab_hover_background).into())
                );
            });
        }
    }

    /// Every colour the style functions paint is one of the active theme's
    /// resolved colours, exactly. Nothing is mixed, faded, or invented at
    /// style time, for any of the three Ultra themes.
    #[test]
    #[cfg(feature = "ultra-themes")]
    fn style_provenance_every_painted_color_is_a_theme_color() {
        for palette in UltraPalette::ALL {
            let resolved = palette.theme().resolve();
            let allowed: Vec<Color> = resolved
                .color_set()
                .into_iter()
                .map(color)
                .chain([Color::TRANSPARENT])
                .collect();
            let painted = with_theme(resolved, paint_every_style);
            assert!(painted.0.len() > 500, "style coverage collapsed");
            let strays: Vec<String> = painted
                .0
                .iter()
                .filter(|(_, value)| !allowed.contains(value))
                .map(|(label, value)| format!("{label} = {value:?}"))
                .collect();
            assert!(
                strays.is_empty(),
                "{}: styles painted colours that are not theme roles:\n{}",
                palette.theme_name(),
                strays.join("\n")
            );
        }
    }

    /// The contrast repair used for custom themes never fires for the Ultra
    /// themes: their segments already meet the targets with token colours.
    #[test]
    #[cfg(feature = "ultra-themes")]
    fn style_provenance_contrast_repair_is_a_no_op_for_ultra_themes() {
        for palette in UltraPalette::ALL {
            let roles = palette.theme().resolve().control_palette();
            with_theme(palette.theme().resolve(), || {
                for selected in [false, true] {
                    for status in BUTTON_STATUSES {
                        let visual = preference_segment_visual(roles, selected, status);
                        let tokens = palette.theme().resolve().color_set();
                        assert!(tokens.contains(&visual.text), "{palette:?} {status:?}");
                        assert!(tokens.contains(&visual.border), "{palette:?} {status:?}");
                    }
                }
            });
        }
    }

    /// The design system's area rule allows a full accent fill only on
    /// elements under about 60px. The app's full-accent fills (primary
    /// buttons, checked checkboxes; see the theme crate's SMALL_FILL_ROLES)
    /// sit on controls of this height.
    #[test]
    fn area_rule_full_accent_fills_are_on_small_controls() {
        const AREA_RULE_LIMIT: f32 = 60.0;
        // Checkboxes keep iced's default 16px box.
        assert!(Metrics::CONTROL < AREA_RULE_LIMIT);
    }

    /// The only colours that are not exact theme roles are the frames of a
    /// toggle animation, and those lie between two exact roles.
    #[test]
    fn style_provenance_animation_frames_lie_between_theme_roles() {
        for palette in ultra_terminal_theme::builtin_themes() {
            with_theme(palette.resolve(), || {
                let theme = iced_theme();
                let on = toggled_control_button(&theme, button::Status::Active).text_color;
                let off = control_button(&theme, button::Status::Active).text_color;
                let middle = animated_toggle_button(&theme, button::Status::Active, 0.5).text_color;
                for (channel, low, high) in [
                    (middle.r, off.r.min(on.r), off.r.max(on.r)),
                    (middle.g, off.g.min(on.g), off.g.max(on.g)),
                    (middle.b, off.b.min(on.b), off.b.max(on.b)),
                ] {
                    assert!((low..=high).contains(&channel), "{palette:?}");
                }
            });
        }
    }

    #[test]
    fn focused_terminal_uses_the_themes_focused_ground() {
        let theme = resolved();
        let idle = terminal_theme_with_focus(false);
        let focused = terminal_theme_with_focus(true);

        assert_eq!(idle.background, rgb(theme.background));
        assert_eq!(focused.background, rgb(theme.background_focused));
        assert_ne!(focused.background, idle.background);
    }

    #[test]
    fn terminal_focus_changes_only_the_semantic_background() {
        let idle = terminal_theme_with_focus(false);
        let focused = terminal_theme_with_focus(true);

        assert_ne!(focused.background, idle.background);
        assert_eq!(focused.foreground, idle.foreground);
        assert_eq!(focused.cursor, idle.cursor);
        assert_eq!(focused.selection, idle.selection);
        assert_eq!(focused.normal, idle.normal);
        assert_eq!(focused.bright, idle.bright);
    }

    #[test]
    fn animated_toggle_style_preserves_exact_semantic_endpoints() {
        let theme = Theme::Dark;
        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
            button::Status::Disabled,
        ] {
            assert_eq!(
                animated_toggle_button(&theme, status, 0.0),
                control_button(&theme, status)
            );
            assert_eq!(
                animated_toggle_button(&theme, status, 1.0),
                toggled_control_button(&theme, status)
            );
        }
    }

    #[test]
    fn command_palette_keyboard_selection_outranks_pointer_hover() {
        let theme = Theme::Dark;
        let selected = command_palette_row(&theme, button::Status::Active, true);
        let selected_under_pointer = command_palette_row(&theme, button::Status::Hovered, true);
        let pointer_hover = command_palette_row(&theme, button::Status::Hovered, false);

        assert_eq!(selected_under_pointer.background, selected.background);
        assert_eq!(selected_under_pointer.border, selected.border);
        assert_eq!(selected.border.width, 1.0);
        assert_eq!(pointer_hover.border.width, 0.0);
        assert_ne!(pointer_hover.background, selected.background);
    }

    #[test]
    fn animated_toggle_style_interpolates_without_changing_geometry() {
        let theme = Theme::Dark;
        let off = control_button(&theme, button::Status::Active);
        let middle = animated_toggle_button(&theme, button::Status::Active, 0.5);
        let on = toggled_control_button(&theme, button::Status::Active);

        assert_ne!(middle.background, off.background);
        assert_ne!(middle.background, on.background);
        assert_eq!(middle.border, off.border);
        assert_eq!(middle.shadow, off.shadow);
        assert_eq!(middle.snap, off.snap);
    }

    #[test]
    fn menu_button_open_state_is_distinct_from_selection_and_idle() {
        let theme = Theme::Dark;
        let idle = menu_button(&theme, button::Status::Active, false, false);
        let open = menu_button(&theme, button::Status::Active, true, false);
        let selected = selected_control_button(&theme, button::Status::Active);

        assert_eq!(idle.background, None);
        assert_ne!(open.background, None);
        assert_ne!(open.background, selected.background);
        assert_eq!(open.border.radius, Metrics::RADIUS_CONTROL.into());
        assert_eq!(open.shadow, Shadow::default());
    }

    #[test]
    fn preference_affordance_does_not_change_global_control_chrome() {
        let theme = Theme::Dark;
        let global = control_button(&theme, button::Status::Active);
        let preference = preference_control_button(&theme, button::Status::Active);
        let menu = menu_button(&theme, button::Status::Active, false, false);
        let toggled = toggled_control_button(&theme, button::Status::Active);

        assert_eq!(global.background, None);
        assert_eq!(global.border.width, 0.0);
        assert_eq!(menu.border.width, 0.0);
        assert_eq!(toggled.border.width, 0.0);
        assert!(preference.background.is_some());
        assert_eq!(preference.border.width, 1.0);
    }

    fn assert_preference_segment_contract(name: &str, roles: ControlPalette) {
        let idle = preference_segment_visual(roles, false, button::Status::Active);
        let selected = preference_segment_visual(roles, true, button::Status::Active);

        assert_eq!(
            idle.background, roles.segmented_track_background,
            "{name}: idle segment must use the resolved control palette"
        );
        assert_eq!(
            selected.background, roles.segmented_active_background,
            "{name}: selected segment must use the resolved control palette"
        );
        assert!(
            selected.border_width > idle.border_width,
            "{name}: the selected indicator must be structurally stronger"
        );

        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
        ] {
            let idle = preference_segment_visual(roles, false, status);
            let selected = preference_segment_visual(roles, true, status);
            assert!(
                contrast_ratio(idle.text, idle.background) >= MIN_PREFERENCE_SEGMENT_TEXT_CONTRAST,
                "{name}: idle {status:?} label must remain legible"
            );
            assert!(
                contrast_ratio(selected.text, selected.background)
                    >= MIN_PREFERENCE_SEGMENT_TEXT_CONTRAST,
                "{name}: selected {status:?} label must remain legible"
            );
            assert!(
                contrast_floor(selected.border, &[selected.background, idle.background])
                    >= MIN_PREFERENCE_SEGMENT_STATE_CONTRAST,
                "{name}: selected {status:?} indicator must remain distinct"
            );
        }

        let selected_hover =
            preference_segment_visual(roles, true, button::Status::Hovered).background;
        let selected_pressed =
            preference_segment_visual(roles, true, button::Status::Pressed).background;
        assert_ne!(
            selected.background, selected_hover,
            "{name}: hover must differ from active"
        );
        assert_ne!(
            selected_hover, selected_pressed,
            "{name}: pressed must differ from hover"
        );

        let disabled = preference_segment_visual(roles, true, button::Status::Disabled);
        assert_eq!(disabled.background, selected.background, "{name}");
        assert_eq!(disabled.border, selected.border, "{name}");
        assert_eq!(disabled.text, roles.disabled_foreground, "{name}");
    }

    #[test]
    fn preference_segments_follow_every_builtin_workbench_palette() {
        let library = ThemeLibrary::builtins();
        for name in library.names() {
            let roles = library.resolve(name).unwrap().control_palette();
            assert_preference_segment_contract(name, roles);
        }
    }

    #[test]
    fn preference_segments_follow_a_custom_workbench_palette() {
        let custom: ThemeSpec = serde_json::from_str(
            r##"{
                "name":"Preference Contrast Fixture",
                "background":"#f6f1ea",
                "foreground":"#29231f",
                "cursor":"#29231f",
                "selection":"#d8c8bd",
                "ansi":["#29231f","#aa3f45","#397458","#987024","#496a9a","#7f4d8f","#2c7880","#e8ddd4"],
                "brights":["#685f59","#c55359","#4f8d6d","#aa8439","#5e80b1","#9564a5","#438f97","#ffffff"]
            }"##,
        )
        .unwrap();
        custom.validate().unwrap();
        assert_preference_segment_contract(&custom.name, custom.resolve().control_palette());
    }
}
