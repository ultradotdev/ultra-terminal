use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
#[cfg(feature = "ultra-themes")]
use std::sync::OnceLock;

use iced::advanced::text::{
    Alignment as TextAlignment, LineHeight, Paragraph, Renderer as TextRenderer, Shaping,
    Text as AdvancedText, Wrapping as AdvancedWrapping,
};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::Wrapping;
use iced::widget::{
    Button, Text, TextInput, button, column, container, mouse_area, responsive, row, scrollable,
    space, stack, text, text_editor, text_input, tooltip,
};
use iced::{Alignment, Color, Element, Length, Padding};
use unicode_segmentation::UnicodeSegmentation;

use crate::{font, palette};

use super::{
    icons::Icon,
    interactive_item::InteractiveItemSurface,
    metrics::{self, Metrics, Typography},
    primitives::{
        self, BorderRole, ContentAlignment, CornerMask, CornerStyle, DrawerEdge, ElevationRole,
        EmbeddedActionRole, InsetRole, InteractionState, InteractiveItemStyle, ItemState,
        PaddingRole, RadiusRole, SelectionIndicatorRole, SelectionRole, SurfaceStyle, SurfaceTone,
        TabLevel,
    },
};

type ButtonStyle = fn(&iced::Theme, button::Status) -> button::Style;

#[cfg(feature = "ultra-themes")]
fn brand_mark_handle() -> iced::widget::image::Handle {
    static HANDLE: OnceLock<iced::widget::image::Handle> = OnceLock::new();
    HANDLE
        .get_or_init(|| {
            iced::widget::image::Handle::from_bytes(
                include_bytes!("../../../../assets/ultra-terminal.iconset/icon_32x32@2x.png")
                    .as_slice(),
            )
        })
        .clone()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlBehavior {
    Momentary,
    Toggle { on: bool },
    Selection { selected: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuButtonRole {
    Status,
    Utility,
}

impl MenuButtonRole {
    fn height(self) -> f32 {
        match self {
            Self::Status => metrics::resolved().dense_row.min(Metrics::STATUS),
            Self::Utility => Metrics::CONTROL,
        }
    }

    const fn label_max_width(self) -> f32 {
        match self {
            Self::Status => 176.0,
            Self::Utility => 112.0,
        }
    }

    const fn tooltip_position(self) -> tooltip::Position {
        match self {
            Self::Status => tooltip::Position::Top,
            Self::Utility => tooltip::Position::Bottom,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuButtonState {
    pub open: bool,
    pub focused: bool,
    pub enabled: bool,
}

impl MenuButtonState {
    pub const fn enabled(open: bool) -> Self {
        Self {
            open,
            focused: false,
            enabled: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimatedToggleVisual {
    progress: f32,
}

impl AnimatedToggleVisual {
    pub fn new(progress: f32) -> Self {
        Self {
            progress: progress.clamp(0.0, 1.0),
        }
    }

    pub fn progress(self) -> f32 {
        self.progress
    }
}

impl InteractionState {
    pub const fn from_button_status(status: button::Status, focused: bool) -> Self {
        Self {
            hovered: matches!(status, button::Status::Hovered),
            pressed: matches!(status, button::Status::Pressed),
            focused,
            disabled: matches!(status, button::Status::Disabled),
        }
    }
}

fn selection_style(role: SelectionRole, selected: bool) -> ButtonStyle {
    match (role, selected) {
        (SelectionRole::Segment, true) => palette::selected_control_button,
        (SelectionRole::Segment, false) => palette::control_button,
        (
            SelectionRole::ProjectRow
            | SelectionRole::WorkspaceTab
            | SelectionRole::ContentTab
            | SelectionRole::ListRow,
            true,
        ) => palette::selected_structural_button,
        (
            SelectionRole::ProjectRow
            | SelectionRole::WorkspaceTab
            | SelectionRole::ContentTab
            | SelectionRole::ListRow,
            false,
        ) => palette::structural_button,
    }
}

fn control_behavior_style(
    behavior: ControlBehavior,
    _interaction: InteractionState,
) -> ButtonStyle {
    match behavior {
        ControlBehavior::Momentary | ControlBehavior::Toggle { on: false } => {
            palette::control_button
        }
        ControlBehavior::Toggle { on: true } => palette::toggled_control_button,
        ControlBehavior::Selection { selected } => {
            selection_style(SelectionRole::Segment, selected)
        }
    }
}

pub fn chrome_icon_button<'a, Message: Clone + 'a>(
    id: &'static str,
    icon: Icon,
    label: &'a str,
    behavior: ControlBehavior,
    enabled: bool,
    message: Message,
) -> Element<'a, Message> {
    let style = move |theme: &iced::Theme, status: button::Status| {
        let interaction = InteractionState::from_button_status(status, false);
        control_behavior_style(behavior, interaction)(theme, status)
    };
    let control = button(container(icon.text()).center(Metrics::CONTROL))
        .width(Metrics::CONTROL)
        .height(Metrics::CONTROL)
        .padding(0)
        .style(style);
    let control = if enabled {
        control.on_press(message)
    } else {
        control
    };
    container(tooltip(
        control,
        primitives::tooltip_surface(label),
        tooltip::Position::Bottom,
    ))
    .id(id)
    .width(Metrics::CONTROL)
    .height(Metrics::CONTROL)
    .into()
}

pub fn branded_chrome_button<'a, Message: Clone + 'a>(
    id: &'static str,
    label: String,
    message: Message,
) -> Element<'a, Message> {
    #[cfg(feature = "ultra-themes")]
    let mark = iced::widget::image(brand_mark_handle())
        .width(Metrics::BRAND_MARK)
        .height(Metrics::BRAND_MARK);
    #[cfg(not(feature = "ultra-themes"))]
    let mark = Icon::Terminal.text().size(Metrics::BRAND_MARK);
    container(tooltip(
        button(container(mark).center(Metrics::CONTROL))
            .on_press(message)
            .width(Metrics::CONTROL)
            .height(Metrics::CONTROL)
            .padding(0)
            .style(palette::control_button),
        primitives::tooltip_surface(label),
        tooltip::Position::Bottom,
    ))
    .id(id)
    .width(Metrics::CONTROL)
    .height(Metrics::CONTROL)
    .into()
}

pub fn animated_chrome_toggle_button<'a, Message: Clone + 'a>(
    id: &'static str,
    icon: Icon,
    label: &'a str,
    _on: bool,
    visual: AnimatedToggleVisual,
    enabled: bool,
    message: Message,
) -> Element<'a, Message> {
    let progress = visual.progress();
    let style = move |theme: &iced::Theme, status: button::Status| {
        palette::animated_toggle_button(theme, status, progress)
    };
    let control = button(container(icon.text()).center(Metrics::CONTROL))
        .width(Metrics::CONTROL)
        .height(Metrics::CONTROL)
        .padding(0)
        .style(style);
    let control = if enabled {
        control.on_press(message)
    } else {
        control
    };
    container(tooltip(
        control,
        primitives::tooltip_surface(label),
        tooltip::Position::Bottom,
    ))
    .id(id)
    .width(Metrics::CONTROL)
    .height(Metrics::CONTROL)
    .into()
}

pub fn icon_button<'a, Message: Clone + 'a>(
    icon: Icon,
    label: &'a str,
    message: Message,
) -> Element<'a, Message> {
    styled_icon_button(icon, label, message, palette::control_button)
}

pub fn tab_icon_button<'a, Message: Clone + 'a>(
    icon: Icon,
    label: &'a str,
    message: Message,
) -> Element<'a, Message> {
    styled_icon_button(icon, label, message, palette::tab_icon_button)
}

fn styled_icon_button<'a, Message: Clone + 'a>(
    icon: Icon,
    label: &'a str,
    message: Message,
    style: fn(&iced::Theme, button::Status) -> button::Style,
) -> Element<'a, Message> {
    tooltip(
        button(container(icon.text()).center(Metrics::CONTROL))
            .on_press(message)
            .width(Metrics::CONTROL)
            .height(Metrics::CONTROL)
            .padding(0)
            .style(style),
        primitives::tooltip_surface(label),
        tooltip::Position::Bottom,
    )
    .into()
}

pub fn icon_button_above<'a, Message: Clone + 'a>(
    icon: Icon,
    label: &'a str,
    message: Message,
) -> Element<'a, Message> {
    tooltip(
        button(container(icon.text()).center(Metrics::CONTROL))
            .on_press(message)
            .width(Metrics::CONTROL)
            .height(Metrics::CONTROL)
            .padding(0)
            .style(palette::control_button),
        primitives::tooltip_surface(label),
        tooltip::Position::Top,
    )
    .into()
}

pub fn preference_icon_button<'a, Message: Clone + 'a>(
    icon: Icon,
    label: &'a str,
    message: Message,
) -> Element<'a, Message> {
    tooltip(
        button(container(icon.text()).center(Metrics::CONTROL))
            .on_press(message)
            .width(Metrics::CONTROL)
            .height(Metrics::CONTROL)
            .padding(0)
            .style(palette::preference_control_button),
        primitives::tooltip_surface(label),
        tooltip::Position::Bottom,
    )
    .into()
}

pub fn disabled_icon_button<'a, Message: Clone + 'a>(
    icon: Icon,
    label: &'a str,
) -> Element<'a, Message> {
    tooltip(
        button(container(icon.text()).center(Metrics::CONTROL))
            .width(Metrics::CONTROL)
            .height(Metrics::CONTROL)
            .padding(0)
            .style(palette::control_button),
        primitives::tooltip_surface(label),
        tooltip::Position::Bottom,
    )
    .into()
}

pub fn disabled_icon_button_above<'a, Message: Clone + 'a>(
    icon: Icon,
    label: &'a str,
) -> Element<'a, Message> {
    tooltip(
        button(container(icon.text()).center(Metrics::CONTROL))
            .width(Metrics::CONTROL)
            .height(Metrics::CONTROL)
            .padding(0)
            .style(palette::control_button),
        primitives::tooltip_surface(label),
        tooltip::Position::Top,
    )
    .into()
}

pub fn embedded_icon_button<'a, Message: Clone + 'a>(
    role: EmbeddedActionRole,
    icon: Icon,
    label: &'a str,
    open: bool,
    message: Message,
) -> Element<'a, Message> {
    embedded_icon_button_enabled(role, icon, label, open, true, message)
}

pub fn embedded_icon_button_enabled<'a, Message: Clone + 'a>(
    role: EmbeddedActionRole,
    icon: Icon,
    label: &'a str,
    open: bool,
    enabled: bool,
    message: Message,
) -> Element<'a, Message> {
    let control = button(container(icon.text()).center(Metrics::CONTROL))
        .width(Metrics::CONTROL)
        .height(Metrics::CONTROL)
        .padding(0)
        .style(move |theme, status| match role {
            EmbeddedActionRole::ItemTrailing | EmbeddedActionRole::TabTrailing => {
                palette::embedded_action_button(theme, status, open)
            }
            EmbeddedActionRole::ItemDestructive => {
                palette::danger_embedded_action_button(theme, status, open)
            }
        });
    let control = if enabled {
        control.on_press(message)
    } else {
        control
    };
    if !embedded_action_shows_hover_label(open) {
        control.into()
    } else {
        tooltip(
            control,
            primitives::tooltip_surface(label),
            tooltip::Position::Bottom,
        )
        .into()
    }
}

pub fn embedded_icon_button_guarded<'a, Message: Clone + 'a>(
    role: EmbeddedActionRole,
    icon: Icon,
    label: &'a str,
    open: bool,
    interaction_enabled: bool,
    message: Message,
) -> Element<'a, Message> {
    let control = button(container(icon.text()).center(Metrics::CONTROL))
        .width(Metrics::CONTROL)
        .height(Metrics::CONTROL)
        .padding(0)
        .style(move |theme, status| {
            let stable_status = guarded_action_status(status);
            match role {
                EmbeddedActionRole::ItemTrailing | EmbeddedActionRole::TabTrailing => {
                    palette::embedded_action_button(theme, stable_status, open)
                }
                EmbeddedActionRole::ItemDestructive => {
                    palette::danger_embedded_action_button(theme, stable_status, open)
                }
            }
        });
    let control = if interaction_enabled {
        control.on_press(message)
    } else {
        control
    };
    if !embedded_action_shows_hover_label(open) {
        control.into()
    } else {
        tooltip(
            control,
            primitives::tooltip_surface(label),
            tooltip::Position::Bottom,
        )
        .into()
    }
}

const fn guarded_action_status(status: button::Status) -> button::Status {
    if matches!(status, button::Status::Disabled) {
        button::Status::Active
    } else {
        status
    }
}

const fn embedded_action_shows_hover_label(open: bool) -> bool {
    !open
}

pub fn selected_icon_button<'a, Message: Clone + 'a>(
    icon: Icon,
    label: &'a str,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    tooltip(
        button(container(icon.text()).center(Metrics::CONTROL))
            .on_press(message)
            .width(Metrics::CONTROL)
            .height(Metrics::CONTROL)
            .padding(0)
            .style(selection_style(SelectionRole::Segment, selected)),
        primitives::tooltip_surface(label),
        tooltip::Position::Bottom,
    )
    .into()
}

pub fn inspector_scope_control<'a, Message: Clone + 'a>(
    icon: Icon,
    tooltip_label: impl Into<String>,
    open: bool,
    message: Message,
) -> Element<'a, Message> {
    menu_button(
        MenuButtonRole::Status,
        icon,
        None,
        tooltip_label,
        MenuButtonState::enabled(open),
        message,
    )
}

pub fn menu_button<'a, Message: Clone + 'a>(
    role: MenuButtonRole,
    icon: Icon,
    label: Option<String>,
    tooltip_label: impl Into<String>,
    state: MenuButtonState,
    message: Message,
) -> Element<'a, Message> {
    let adornment = |icon: Icon| {
        container(
            icon.text()
                .line_height(iced::widget::text::LineHeight::Relative(1.0)),
        )
        .width(Metrics::ICON)
        .height(role.height())
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
    };
    let mut content = row![adornment(icon)]
        .spacing(Metrics::SPACE_1)
        .height(role.height())
        .align_y(Alignment::Center);
    if let Some(label) = label.filter(|label| !label.is_empty()) {
        content = content.push(
            text(leading_ellipsize(&label, role.label_max_width()))
                .size(Typography::METADATA)
                .wrapping(Wrapping::None),
        );
    }
    content = content.push(adornment(Icon::ChevronDown));
    let control = button(content)
        .height(role.height())
        .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
        .style(move |theme, status| match role {
            MenuButtonRole::Status => {
                palette::status_menu_button(theme, status, state.open, state.focused)
            }
            MenuButtonRole::Utility => {
                palette::menu_button(theme, status, state.open, state.focused)
            }
        });
    let control = if state.enabled {
        control.on_press(message)
    } else {
        control
    };
    if menu_button_shows_hover_label(state) {
        tooltip(
            control,
            primitives::tooltip_surface(tooltip_label),
            role.tooltip_position(),
        )
        .into()
    } else {
        control.into()
    }
}

const fn menu_button_shows_hover_label(state: MenuButtonState) -> bool {
    !state.open
}

pub fn status_context_label<'a, Message: 'a>(
    label: impl Into<String>,
    tooltip_label: impl Into<String>,
) -> Element<'a, Message> {
    tooltip(
        container(
            text(label.into())
                .size(Typography::METADATA)
                .color(palette::status_text())
                .width(Length::Fill)
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .clip(true),
        primitives::tooltip_surface(tooltip_label),
        tooltip::Position::Top,
    )
    .into()
}

/// Single-line status bar text that takes the remaining row width and is
/// clipped to it. A bare `Wrapping::None` text draws past its own bounds, so
/// a long path would run underneath the controls that follow it.
pub fn status_fill_text<'a, Message: 'a>(label: impl Into<String>) -> Element<'a, Message> {
    container(
        text(label.into())
            .size(Typography::METADATA)
            .width(Length::Fill)
            .wrapping(Wrapping::None),
    )
    .width(Length::Fill)
    .clip(true)
    .into()
}

#[derive(Clone, Copy)]
pub enum ActionKind {
    Primary,
    Neutral,
    Danger,
}

#[derive(Clone, Copy)]
pub enum DiffTone {
    Added,
    Removed,
    Context,
    Hunk,
}

pub fn action_button<'a, Message: Clone + 'a>(
    label: &'a str,
    message: Message,
    kind: ActionKind,
) -> Button<'a, Message> {
    action_button_content(text(label), message, kind)
}

pub fn owned_action_button<'a, Message: Clone + 'a>(
    label: String,
    message: Message,
    kind: ActionKind,
) -> Button<'a, Message> {
    action_button_content(text(label), message, kind)
}

pub fn bounded_action_button<'a, Message: Clone + 'a>(
    label: String,
    message: Message,
    kind: ActionKind,
) -> Button<'a, Message> {
    action_button_content(text(label).wrapping(Wrapping::None), message, kind).width(Length::Fill)
}

pub fn preference_action_button<'a, Message: Clone + 'a>(
    label: &'a str,
    message: Message,
    kind: ActionKind,
) -> Button<'a, Message> {
    preference_action_button_content(text(label), message, kind)
}

pub fn preference_bounded_action_button<'a, Message: Clone + 'a>(
    label: String,
    message: Message,
    kind: ActionKind,
) -> Button<'a, Message> {
    preference_action_button_content(text(label).wrapping(Wrapping::None), message, kind)
        .width(Length::Fill)
}

fn preference_action_button_content<'a, Message: Clone + 'a>(
    label: Text<'a>,
    message: Message,
    kind: ActionKind,
) -> Button<'a, Message> {
    let control = metrics::resolved().control;
    button(
        container(label.size(Typography::PRIMARY))
            .height(control)
            .center_y(control),
    )
    .on_press(message)
    .height(control)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .style(match kind {
        ActionKind::Primary => palette::primary_preference_action_button,
        ActionKind::Neutral => palette::preference_control_button,
        ActionKind::Danger => palette::danger_preference_control_button,
    })
}

fn action_button_content<'a, Message: Clone + 'a>(
    label: Text<'a>,
    message: Message,
    kind: ActionKind,
) -> Button<'a, Message> {
    let control = metrics::resolved().control;
    button(
        container(label.size(Typography::PRIMARY))
            .height(control)
            .center_y(control),
    )
    .on_press(message)
    .height(control)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .style(match kind {
        ActionKind::Primary => palette::primary_action_button,
        ActionKind::Neutral => palette::control_button,
        ActionKind::Danger => palette::danger_control_button,
    })
}

pub fn disabled_action_button<'a, Message: Clone + 'a>(label: &'a str) -> Button<'a, Message> {
    let control = metrics::resolved().control;
    button(
        container(text(label).size(Typography::PRIMARY))
            .height(control)
            .center_y(control),
    )
    .height(control)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .style(palette::control_button)
}

pub fn text_field<'a, Message: Clone + 'a>(
    placeholder: &'a str,
    value: &'a str,
    id: &'static str,
    on_input: impl Fn(String) -> Message + 'a,
) -> TextInput<'a, Message> {
    text_input(placeholder, value)
        .id(id)
        .on_input(on_input)
        .size(Typography::PRIMARY)
        .padding(Padding::from([
            Metrics::SPACE_2 as u16,
            Metrics::SPACE_3 as u16,
        ]))
        .style(palette::input)
}

pub fn file_filter<'a, Message: Clone + 'a>(
    value: &'a str,
    on_input: impl Fn(String) -> Message + 'a,
) -> TextInput<'a, Message> {
    text_field("Filter files", value, "file-filter-input", on_input)
        .icon(super::icons::search_input_icon())
        .style(palette::file_filter)
}

pub fn compact_text_field<'a, Message: Clone + 'a>(
    placeholder: &'a str,
    value: &'a str,
    id: impl Into<iced::widget::Id>,
    on_input: impl Fn(String) -> Message + 'a,
) -> TextInput<'a, Message> {
    text_input(placeholder, value)
        .id(id)
        .on_input(on_input)
        .size(Typography::PRIMARY)
        .padding(Padding::from([
            Metrics::SPACE_1 as u16,
            Metrics::SPACE_2 as u16,
        ]))
        .style(palette::input)
}

pub fn multiline_field<'a, Message: Clone + 'a>(
    content: &'a text_editor::Content,
    placeholder: &'a str,
    on_action: impl Fn(text_editor::Action) -> Message + 'a,
) -> Element<'a, Message> {
    let content_height = ((content.line_count().max(1) as f32)
        * Metrics::MODAL_MULTILINE_LINE_HEIGHT
        + Metrics::SPACE_2 * 2.0)
        .max(Metrics::MODAL_MULTILINE_FIELD_HEIGHT);
    let editor = text_editor(content)
        .placeholder(placeholder)
        .on_action(on_action)
        .size(Typography::PRIMARY)
        .height(content_height)
        .min_height(content_height)
        .padding(Metrics::SPACE_2)
        .style(palette::text_editor_input);
    scrollable(editor)
        .style(palette::scrollable)
        .height(Metrics::MODAL_MULTILINE_FIELD_HEIGHT)
        .direction(Direction::Vertical(
            Scrollbar::new()
                .width(Metrics::DIFF_SCROLLBAR)
                .scroller_width(Metrics::DIFF_SCROLLBAR),
        ))
        .into()
}

pub fn collapsible_section_header<'a, Message: Clone + 'a>(
    label: impl Into<String>,
    count: usize,
    expanded: bool,
    on_toggle: Message,
) -> Element<'a, Message> {
    let content = row![
        if expanded {
            Icon::ChevronDown.text()
        } else {
            Icon::ChevronRight.text()
        },
        text(label.into())
            .size(Typography::SECONDARY)
            .color(palette::color(palette::workbench().text_primary)),
        space().width(Length::Fill),
        text(count.to_string())
            .size(Typography::SECONDARY)
            .color(palette::text_muted()),
    ]
    .spacing(Metrics::SPACE_1)
    .align_y(Alignment::Center);
    button(
        container(content)
            .height(Metrics::CONTROL)
            .center_y(Metrics::CONTROL),
    )
    .on_press(on_toggle)
    .width(Length::Fill)
    .height(Metrics::CONTROL)
    .padding(Padding::from([0.0, Metrics::SPACE_2]))
    .style(palette::section_header_button)
    .into()
}

pub fn menu_row<'a, Message: Clone + 'a>(
    label: impl Into<String>,
    message: Message,
    kind: ActionKind,
) -> Element<'a, Message> {
    menu_row_with_state(label, message, kind, false)
}

pub fn menu_row_with_state<'a, Message: Clone + 'a>(
    label: impl Into<String>,
    message: Message,
    kind: ActionKind,
    focused: bool,
) -> Element<'a, Message> {
    let label = label.into();
    let control = metrics::resolved().control;
    button(
        container(text(label).size(Typography::MENU).wrapping(Wrapping::None))
            .height(control)
            .width(Length::Fill)
            .center_y(control),
    )
    .on_press(message)
    .width(Length::Fill)
    .height(control)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .style(move |theme: &iced::Theme, status: button::Status| {
        let mut style = match kind {
            ActionKind::Primary => palette::selected_structural_button(theme, status),
            ActionKind::Neutral => palette::structural_button(theme, status),
            ActionKind::Danger => palette::danger_structural_button(theme, status),
        };
        if focused {
            style.background = palette::selected_structural_button(theme, status).background;
        }
        style
    })
    .into()
}

pub fn menu_icon_row<'a, Message: Clone + 'a>(
    icon: Icon,
    label: impl Into<String>,
    message: Message,
    selected: bool,
) -> Element<'a, Message> {
    let control = metrics::resolved().control;
    let trailing: Element<'_, Message> = if selected {
        container(Icon::Check.text()).center(Metrics::ICON).into()
    } else {
        space().width(Metrics::ICON).into()
    };
    button(
        container(
            row![
                container(icon.text()).center(Metrics::ICON),
                text(label.into())
                    .size(Typography::MENU)
                    .wrapping(Wrapping::None)
                    .width(Length::Fill),
                trailing,
            ]
            .spacing(Metrics::SPACE_2)
            .align_y(Alignment::Center),
        )
        .height(control)
        .width(Length::Fill)
        .center_y(control),
    )
    .on_press(message)
    .width(Length::Fill)
    .height(control)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .style(move |theme, status| {
        if selected {
            palette::selected_structural_button(theme, status)
        } else {
            palette::structural_button(theme, status)
        }
    })
    .into()
}

pub fn language_mode_row<'a, Message: Clone + 'a>(
    label: impl Into<String>,
    extensions: impl Into<String>,
    selected: bool,
    focused: bool,
    message: Message,
) -> Element<'a, Message> {
    let control = metrics::resolved().control;
    let trailing: Element<'_, Message> = if selected {
        container(Icon::Check.text()).center(Metrics::ICON).into()
    } else {
        space().width(Metrics::ICON).into()
    };
    button(
        container(
            row![
                text(label.into())
                    .size(Typography::MENU)
                    .wrapping(Wrapping::None)
                    .width(Length::Fill),
                text(extensions.into())
                    .size(Typography::METADATA)
                    .color(palette::text_muted())
                    .wrapping(Wrapping::None),
                trailing,
            ]
            .spacing(Metrics::SPACE_2)
            .align_y(Alignment::Center),
        )
        .height(control)
        .width(Length::Fill)
        .center_y(control),
    )
    .on_press(message)
    .width(Length::Fill)
    .height(control)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .style(move |theme, status| {
        let mut style = if selected {
            palette::selected_structural_button(theme, status)
        } else {
            palette::structural_button(theme, status)
        };
        if focused {
            style.background = palette::selected_structural_button(theme, status).background;
        }
        style
    })
    .into()
}

pub fn menu_row_with_state_and_tooltip<'a, Message: Clone + 'a>(
    label: impl Into<String>,
    tooltip_label: impl Into<String>,
    message: Message,
    kind: ActionKind,
    focused: bool,
) -> Element<'a, Message> {
    tooltip(
        menu_row_with_state(label, message, kind, focused),
        primitives::tooltip_surface(tooltip_label),
        tooltip::Position::Left,
    )
    .into()
}

pub fn menu_section_label<'a, Message: 'a>(label: impl Into<String>) -> Element<'a, Message> {
    container(
        text(label.into())
            .size(Typography::METADATA)
            .color(palette::text_muted()),
    )
    .width(Length::Fill)
    .height(Metrics::CONTROL)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .center_y(Metrics::CONTROL)
    .into()
}

pub fn menu_empty_row<'a, Message: 'a>(label: impl Into<String>) -> Element<'a, Message> {
    container(
        text(label.into())
            .size(Typography::SECONDARY)
            .color(palette::text_muted()),
    )
    .width(Length::Fill)
    .height(Metrics::CONTROL)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .center_y(Metrics::CONTROL)
    .into()
}

pub fn overlay_menu<'a, Message: 'a>(
    title: &'a str,
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    overlay_menu_at_width(title, content, Metrics::OVERLAY_MENU_WIDTH)
}

pub fn overlay_menu_at_width<'a, Message: 'a>(
    title: &'a str,
    content: Element<'a, Message>,
    width: f32,
) -> Element<'a, Message> {
    let contents = column![
        text(title)
            .size(Typography::MENU)
            .color(palette::text_muted()),
        content
    ]
    .spacing(Metrics::SPACE_1)
    .width(Length::Fill);
    overlay_menu_items_at_width(contents.into(), width)
}

pub fn overlay_menu_items_at_width<'a, Message: 'a>(
    content: Element<'a, Message>,
    width: f32,
) -> Element<'a, Message> {
    container(primitives::surface(
        content,
        SurfaceStyle::default()
            .tone(SurfaceTone::Raised)
            .border(BorderRole::Strong)
            .radius(RadiusRole::Overlay)
            .elevation(ElevationRole::Popover)
            .padding(PaddingRole::Control)
            .alignment(ContentAlignment::TopLeading),
    ))
    .width(width)
    .into()
}

pub fn dialog<'a, Message: 'a>(
    title: &'a str,
    body: String,
    actions: Element<'a, Message>,
) -> Element<'a, Message> {
    container(
        column![
            text(title).size(Typography::TITLE),
            text(body)
                .size(Typography::SECONDARY)
                .color(palette::text_muted()),
            container(actions)
                .width(Length::Fill)
                .align_right(Length::Fill),
        ]
        .spacing(Metrics::SPACE_4),
    )
    .width(Metrics::DIALOG_WIDTH)
    .padding(Metrics::SPACE_5)
    .style(palette::raised_panel)
    .into()
}

pub fn form_dialog<'a, Message: 'a>(
    title: &'a str,
    content: impl Into<Element<'a, Message>>,
    actions: Element<'a, Message>,
) -> Element<'a, Message> {
    container(
        column![
            text(title).size(Typography::TITLE),
            content.into(),
            container(actions)
                .width(Length::Fill)
                .align_right(Length::Fill),
        ]
        .spacing(Metrics::SPACE_4),
    )
    .width(Metrics::DIALOG_WIDTH)
    .padding(Metrics::SPACE_5)
    .style(palette::raised_panel)
    .into()
}

pub fn empty_state<'a, Message: 'a>(label: &'a str) -> Element<'a, Message> {
    container(
        text(label)
            .size(Typography::PRIMARY)
            .color(palette::text_muted()),
    )
    .center(Length::Fill)
    .into()
}

pub fn diff_line<'a, Message: 'a>(content: &'a str, tone: DiffTone) -> Element<'a, Message> {
    let text_color = match tone {
        DiffTone::Added => palette::git_added_text(),
        DiffTone::Removed => palette::git_removed_text(),
        DiffTone::Hunk => palette::git_hunk_text(),
        DiffTone::Context => palette::color(palette::workbench().text_secondary),
    };
    container(
        text(content)
            .font(font::terminal_font())
            .size(Typography::CODE)
            .color(text_color),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        Metrics::SPACE_1 as u16,
        Metrics::SPACE_3 as u16,
    ]))
    .style(match tone {
        DiffTone::Added => palette::diff_added,
        DiffTone::Removed => palette::diff_removed,
        DiffTone::Hunk => palette::diff_hunk,
        DiffTone::Context => palette::transparent,
    })
    .into()
}

pub fn metadata_badge<'a, Message: 'a>(label: String) -> Element<'a, Message> {
    container(
        text(label)
            .size(Typography::METADATA)
            .color(palette::text_muted()),
    )
    .height(Length::Shrink)
    .padding(Padding::from([
        Metrics::SPACE_1 as u16,
        Metrics::SPACE_2 as u16,
    ]))
    .style(palette::mantle)
    .into()
}

pub fn front_matter_disclosure<'a, Message: Clone + 'a>(
    format: &'a str,
    expanded: bool,
    message: Message,
) -> Element<'a, Message> {
    let dense_row = metrics::resolved().dense_row;
    button(
        row![
            if expanded {
                Icon::ChevronDown.text()
            } else {
                Icon::ChevronRight.text()
            },
            text("Front matter").size(Typography::SECONDARY),
            space().width(Length::Fill),
            metadata_badge(format.to_owned()),
        ]
        .spacing(Metrics::SPACE_2)
        .align_y(Alignment::Center),
    )
    .on_press(message)
    .width(Length::Fill)
    .height(dense_row)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .style(palette::structural_button)
    .into()
}

pub fn toolbar<'a, Message: 'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    let control = metrics::resolved().control;
    container(content)
        .height(control)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into()
}

pub fn design_lab_section<'a, Message: 'a>(
    title: &'a str,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(
        column![
            text(title)
                .size(Typography::PRIMARY)
                .color(palette::text_muted()),
            content.into(),
        ]
        .spacing(Metrics::SPACE_2),
    )
    .padding(Metrics::SPACE_3)
    .width(Length::Fill)
    .style(palette::panel)
    .into()
}

pub fn section_heading<'a, Message: 'a>(
    title: &'a str,
    description: &'a str,
) -> Element<'a, Message> {
    container(
        column![
            text(title).size(Typography::TITLE),
            text(description)
                .size(Typography::SECONDARY)
                .color(palette::text_muted()),
        ]
        .spacing(Metrics::SPACE_1),
    )
    .width(Length::Fill)
    .padding(Padding::from([Metrics::SPACE_4 as u16, 0]))
    .into()
}

pub fn setting_row<'a, Message: 'a>(
    title: &'a str,
    description: impl Into<String>,
    control: Element<'a, Message>,
) -> Element<'a, Message> {
    let description = description.into();
    container(
        row![
            column![
                text(title).size(Typography::PRIMARY),
                text(description)
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
            ]
            .spacing(Metrics::SPACE_1)
            .width(Length::Fill),
            container(control).align_right(Length::Shrink),
        ]
        .spacing(Metrics::SPACE_4)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Metrics::SETTING_ROW)
    .padding(Padding::from([0, Metrics::SPACE_3 as u16]))
    .align_y(Alignment::Center)
    .style(palette::panel)
    .into()
}

pub fn setting_block<'a, Message: 'a>(
    title: &'a str,
    description: impl Into<String>,
    control: Element<'a, Message>,
) -> Element<'a, Message> {
    container(
        column![
            text(title).size(Typography::PRIMARY),
            text(description.into())
                .size(Typography::METADATA)
                .color(palette::text_muted()),
            control,
        ]
        .spacing(Metrics::SPACE_2)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Metrics::SPACE_3)
    .style(palette::panel)
    .into()
}

pub fn preference_nav_row<'a, Message: Clone + 'a>(
    label: &'a str,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    let control = metrics::resolved().control;
    button(
        container(text(label).size(Typography::PRIMARY))
            .width(Length::Fill)
            .height(control)
            .center_y(control),
    )
    .on_press(message)
    .width(Length::Fill)
    .height(control)
    .padding(Padding::from([0, Metrics::SPACE_3 as u16]))
    .style(if selected {
        palette::selected_structural_button
    } else {
        palette::structural_button
    })
    .into()
}

pub fn command_row<'a, Message: Clone + 'a>(
    label: &'a str,
    shortcut: &'a str,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    let control = metrics::resolved().control;
    button(
        container(
            row![
                text(label).size(Typography::PRIMARY),
                space().width(Length::Fill),
                text(shortcut)
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
            ]
            .spacing(Metrics::SPACE_3)
            .align_y(Alignment::Center),
        )
        .height(control)
        .center_y(control),
    )
    .on_press(message)
    .width(Length::Fill)
    .height(control)
    .padding(Padding::from([0, Metrics::SPACE_3 as u16]))
    .style(if selected {
        palette::selected_structural_button
    } else {
        palette::structural_button
    })
    .into()
}

pub fn command_palette_row<'a, Message: Clone + 'a>(
    icon: Icon,
    label: String,
    description: String,
    shortcut: String,
    disabled_reason: Option<String>,
    selected: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    let detail = disabled_reason.clone().unwrap_or(description);
    let content = row![
        container(icon.text()).width(24.0),
        column![
            text(label).size(Typography::PRIMARY),
            text(detail)
                .size(Typography::METADATA)
                .color(if disabled_reason.is_some() {
                    palette::color(palette::workbench().accent_danger)
                } else {
                    palette::text_muted()
                }),
        ]
        .spacing(Metrics::SPACE_1)
        .width(Length::Fill),
        text(shortcut)
            .size(Typography::METADATA)
            .color(palette::text_muted()),
    ]
    .spacing(Metrics::SPACE_2)
    .align_y(Alignment::Center);
    let mut control = button(
        container(content)
            .height(Metrics::COMMAND_PALETTE_ROW)
            .center_y(Metrics::COMMAND_PALETTE_ROW),
    )
    .width(Length::Fill)
    .height(Metrics::COMMAND_PALETTE_ROW)
    .padding(Padding::from([0, Metrics::SPACE_3 as u16]))
    .style(move |theme, status| palette::command_palette_row(theme, status, selected));
    if let Some(message) = message {
        control = control.on_press(message);
    }
    control.into()
}

pub fn theme_row<'a, Message: Clone + 'a>(
    name: &'a str,
    selected: bool,
    colors: [Color; 5],
    message: Message,
) -> Element<'a, Message> {
    let mut swatches = row![].spacing(Metrics::SPACE_1);
    for color in colors {
        swatches = swatches.push(
            container("")
                .width(Metrics::SWATCH)
                .height(Metrics::SWATCH)
                .style(move |_| palette::swatch(color)),
        );
    }
    button(
        container(
            row![
                swatches,
                text(name).size(Typography::PRIMARY),
                space().width(Length::Fill),
                text(if selected { "Selected" } else { "" })
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
            ]
            .spacing(Metrics::SPACE_3)
            .align_y(Alignment::Center),
        )
        .height(Metrics::SETTING_ROW)
        .center_y(Metrics::SETTING_ROW),
    )
    .on_press(message)
    .width(Length::Fill)
    .height(Metrics::SETTING_ROW)
    .padding(Padding::from([0, Metrics::SPACE_3 as u16]))
    .style(if selected {
        palette::selected_structural_button
    } else {
        palette::structural_button
    })
    .into()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectRowMetadata {
    Plain(String),
    GitChanges {
        language: Option<String>,
        added: usize,
        removed: usize,
    },
}

impl ProjectRowMetadata {
    pub fn plain(value: impl Into<String>) -> Self {
        Self::Plain(value.into())
    }
}

fn project_row_metadata<'a, Message: 'a>(metadata: ProjectRowMetadata) -> Element<'a, Message> {
    match metadata {
        ProjectRowMetadata::Plain(value) => text(value)
            .size(Typography::METADATA)
            .color(palette::text_muted())
            .width(Length::Fill)
            .wrapping(Wrapping::None)
            .into(),
        ProjectRowMetadata::GitChanges {
            language,
            added,
            removed,
        } => {
            let mut metadata = row![].spacing(Metrics::SPACE_1).width(Length::Fill);
            if let Some(language) = language {
                metadata = metadata.push(
                    text(format!("{language} ·"))
                        .size(Typography::METADATA)
                        .color(palette::text_muted()),
                );
            }
            metadata
                .push(
                    text(format!("+{added}"))
                        .size(Typography::METADATA)
                        .color(palette::git_added_text()),
                )
                .push(
                    text(format!("−{removed}"))
                        .size(Typography::METADATA)
                        .color(palette::git_removed_text()),
                )
                .clip(true)
                .into()
        }
    }
}

pub fn project_row<'a, Message: Clone + 'a>(
    name: &'a str,
    path: String,
    metadata: ProjectRowMetadata,
    selected: bool,
    expanded: bool,
    pointer_feedback_blocked: bool,
    select: Message,
    trailing: Element<'a, Message>,
) -> Element<'a, Message> {
    let details = column![
        text(name)
            .size(Typography::PRIMARY)
            .width(Length::Fill)
            .wrapping(Wrapping::None),
        text(path)
            .size(Typography::METADATA)
            .color(palette::text_muted())
            .width(Length::Fill)
            .wrapping(Wrapping::None),
        project_row_metadata(metadata),
    ]
    .spacing(Metrics::SPACE_1)
    .width(Length::Fill);
    InteractiveListItem::view(
        details.into(),
        Some(trailing),
        ItemState {
            interaction: InteractionState::default(),
            selected,
            expanded,
            pointer_feedback_blocked,
        },
        InteractiveItemStyle::PROJECT_ROW,
        SelectionRole::ProjectRow,
        select,
    )
}

pub fn agent_session_row<'a, Message: Clone + 'a>(
    title: String,
    context: String,
    selected: bool,
    focused: bool,
    select: Message,
    activate: Message,
    trailing: Element<'a, Message>,
) -> Element<'a, Message> {
    let focus_indicator = container(
        text(if focused { "●" } else { "○" })
            .size(Typography::METADATA)
            .color(if focused {
                palette::color(palette::agents().thinking_label)
            } else {
                palette::text_muted()
            }),
    )
    .width(Metrics::ICON)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center);
    let details = column![
        text(title)
            .size(Typography::SECONDARY)
            .width(Length::Fill)
            .wrapping(Wrapping::None),
        text(context)
            .size(Typography::METADATA)
            .color(palette::text_muted())
            .width(Length::Fill)
            .wrapping(Wrapping::None),
    ]
    .spacing(Metrics::SPACE_1)
    .width(Length::Fill);
    let content = row![focus_indicator, details]
        .spacing(Metrics::SPACE_2)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .clip(true);
    InteractiveListItem::view_with_activation(
        content.into(),
        Some(trailing),
        ItemState {
            interaction: InteractionState::default(),
            selected,
            expanded: false,
            pointer_feedback_blocked: false,
        },
        InteractiveItemStyle::AGENT_SESSION_ROW,
        SelectionRole::ListRow,
        select,
        activate,
    )
}

pub struct InteractiveListItem;

impl InteractiveListItem {
    pub fn view<'a, Message: Clone + 'a>(
        content: Element<'a, Message>,
        trailing: Option<Element<'a, Message>>,
        state: ItemState,
        contract: InteractiveItemStyle,
        _selection_role: SelectionRole,
        select: Message,
    ) -> Element<'a, Message> {
        Self::view_with_geometry(
            content,
            trailing,
            None,
            state,
            contract,
            select,
            None,
            Metrics::PROJECT_ROW,
            Metrics::SPACE_2,
        )
    }

    pub fn view_with_activation<'a, Message: Clone + 'a>(
        content: Element<'a, Message>,
        trailing: Option<Element<'a, Message>>,
        state: ItemState,
        contract: InteractiveItemStyle,
        _selection_role: SelectionRole,
        select: Message,
        activate: Message,
    ) -> Element<'a, Message> {
        Self::view_with_geometry(
            content,
            trailing,
            None,
            state,
            contract,
            select,
            Some(activate),
            Metrics::PROJECT_ROW,
            Metrics::SPACE_2,
        )
    }

    pub fn view_at_height<'a, Message: Clone + 'a>(
        content: Element<'a, Message>,
        trailing: Option<Element<'a, Message>>,
        state: ItemState,
        contract: InteractiveItemStyle,
        _selection_role: SelectionRole,
        select: Message,
        height: f32,
    ) -> Element<'a, Message> {
        Self::view_with_geometry(
            content,
            trailing,
            None,
            state,
            contract,
            select,
            None,
            height,
            ((height - Metrics::CONTROL) / 2.0).max(0.0),
        )
    }

    pub fn view_at_height_with_trailing_width<'a, Message: Clone + 'a>(
        content: Element<'a, Message>,
        trailing: Option<Element<'a, Message>>,
        trailing_width: f32,
        state: ItemState,
        contract: InteractiveItemStyle,
        _selection_role: SelectionRole,
        select: Message,
        height: f32,
    ) -> Element<'a, Message> {
        Self::view_with_geometry(
            content,
            trailing,
            Some(trailing_width),
            state,
            contract,
            select,
            None,
            height,
            ((height - Metrics::CONTROL) / 2.0).max(0.0),
        )
    }

    fn view_with_geometry<'a, Message: Clone + 'a>(
        content: Element<'a, Message>,
        trailing: Option<Element<'a, Message>>,
        trailing_width: Option<f32>,
        state: ItemState,
        contract: InteractiveItemStyle,
        select: Message,
        activate: Option<Message>,
        height: f32,
        vertical_inset: f32,
    ) -> Element<'a, Message> {
        let content_inset = contract.content_inset.value();
        let trailing_reservation = trailing
            .as_ref()
            .map(|_| trailing_width.unwrap_or(metrics::resolved().control) + content_inset)
            .unwrap_or(0.0);
        let corners = contract.corners.resolved();
        let primary_content = container(content)
            .height(Length::Fill)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .clip(true);
        let primary: Element<'a, Message> = if let Some(activate) = activate {
            mouse_area(
                container(primary_content)
                    .width(Length::Fill)
                    .height(height)
                    .padding(Padding {
                        top: vertical_inset,
                        right: content_inset + trailing_reservation,
                        bottom: vertical_inset,
                        left: content_inset,
                    }),
            )
            .on_press(select)
            .on_double_click(activate)
            .interaction(iced::mouse::Interaction::Pointer)
            .into()
        } else {
            button(primary_content)
                .on_press(select)
                .width(Length::Fill)
                .height(height)
                .padding(Padding {
                    top: vertical_inset,
                    right: content_inset + trailing_reservation,
                    bottom: vertical_inset,
                    left: content_inset,
                })
                .style(move |theme: &iced::Theme, status: button::Status| {
                    let mut style = palette::transparent_structural_button(theme, status);
                    style.border.radius = corners;
                    style
                })
                .clip(true)
                .into()
        };

        let mut layers: Vec<Element<'a, Message>> = vec![primary];
        if let Some(trailing) = trailing {
            layers.push(
                container(trailing)
                    .width(Length::Fill)
                    .height(height)
                    .padding(Padding {
                        top: 0.0,
                        right: content_inset,
                        bottom: 0.0,
                        left: 0.0,
                    })
                    .align_right(Length::Fill)
                    .align_y(Alignment::Center)
                    .into(),
            );
        }

        InteractiveItemSurface::new(
            container(stack(layers).width(Length::Fill).height(height))
                .width(Length::Fill)
                .clip(true),
            state,
            contract,
        )
        .into()
    }
}

fn tab_foundation<'a, Message: Clone + 'a>(
    label: impl Into<String>,
    tooltip_label: impl Into<String>,
    level: TabLevel,
    selected: bool,
    focused: bool,
    dirty: bool,
    select: Option<Message>,
    close_enabled: bool,
    close: Message,
) -> Element<'a, Message> {
    let label = label.into();
    let tooltip_label = tooltip_label.into();
    let full_label = if dirty { format!("{label} •") } else { label };
    let (height, max_label_width, trailing_inset, close_label) = match level {
        TabLevel::Workspace => (
            Metrics::HEADER,
            Metrics::TAB_LABEL,
            Metrics::TAB_TRAILING_INSET,
            "Close terminal tab",
        ),
        TabLevel::Content => (
            Metrics::HEADER,
            Metrics::CONTENT_TAB_LABEL,
            Metrics::CONTENT_TAB_TRAILING_INSET,
            "Close content tab",
        ),
    };
    let contract = InteractiveItemStyle::for_tab(level);
    let text_inset = contract.content_inset.value();
    let max_text_width = (max_label_width - text_inset * 2.0).max(0.0);
    let resolved_label = tab_label(&full_label, max_text_width);
    let text_width = measure_ux_text(&full_label).min(max_text_width);
    let label_width = (text_width + text_inset * 2.0).min(max_label_width);
    let primary_content = container(
        text(resolved_label)
            .size(Typography::PRIMARY)
            .wrapping(Wrapping::None),
    )
    .width(label_width)
    .height(height)
    .center_y(height)
    .padding(Padding::from([0, contract.content_inset.value() as u16]))
    .clip(true);
    let primary: Element<'_, Message> = match select {
        Some(select) => button(primary_content)
            .on_press(select)
            .width(label_width)
            .height(height)
            .padding(0)
            .clip(true)
            .style(palette::transparent_structural_button)
            .into(),
        None => primary_content.into(),
    };
    let primary: Element<'_, Message> = tooltip(
        primary,
        primitives::tooltip_surface(tooltip_label),
        tooltip::Position::Bottom,
    )
    .into();
    let trailing = embedded_icon_button_enabled(
        EmbeddedActionRole::TabTrailing,
        Icon::Close,
        if close_enabled {
            close_label
        } else {
            "At least one terminal tab is required"
        },
        false,
        close_enabled,
        close,
    );
    let total_width = label_width + Metrics::TAB_CLOSE + trailing_inset;

    InteractiveItemSurface::new(
        container(
            stack(vec![
                primary,
                container(trailing)
                    .width(total_width)
                    .height(height)
                    .padding(Padding {
                        top: 0.0,
                        right: trailing_inset,
                        bottom: 0.0,
                        left: 0.0,
                    })
                    .align_right(Length::Fill)
                    .align_y(Alignment::Center)
                    .into(),
            ])
            .width(total_width)
            .height(height),
        )
        .width(total_width)
        .height(height)
        .padding(contract.selection_inset.value())
        .clip(true),
        ItemState {
            interaction: InteractionState {
                focused,
                ..InteractionState::default()
            },
            selected,
            expanded: false,
            pointer_feedback_blocked: false,
        },
        contract,
    )
    .into()
}

pub struct WorkspaceTab;

impl WorkspaceTab {
    pub fn view<'a, Message: Clone + 'a>(
        label: impl Into<String>,
        tooltip_label: impl Into<String>,
        selected: bool,
        dirty: bool,
        select: Message,
        close: Message,
    ) -> Element<'a, Message> {
        tab_foundation(
            label,
            tooltip_label,
            TabLevel::Workspace,
            selected,
            false,
            dirty,
            Some(select),
            true,
            close,
        )
    }

    pub fn view_with_close_enabled_pointer_owned<'a, Message: Clone + 'a>(
        label: impl Into<String>,
        tooltip_label: impl Into<String>,
        selected: bool,
        focused: bool,
        dirty: bool,
        close_enabled: bool,
        close: Message,
    ) -> Element<'a, Message> {
        tab_foundation(
            label,
            tooltip_label,
            TabLevel::Workspace,
            selected,
            focused,
            dirty,
            None,
            close_enabled,
            close,
        )
    }
}

pub struct ContentTab;

impl ContentTab {
    pub fn view<'a, Message: Clone + 'a>(
        label: impl Into<String>,
        selected: bool,
        dirty: bool,
        select: Message,
        close: Message,
    ) -> Element<'a, Message> {
        let label = label.into();
        tab_foundation(
            label.clone(),
            label,
            TabLevel::Content,
            selected,
            false,
            dirty,
            Some(select),
            true,
            close,
        )
    }

    pub fn view_pointer_owned<'a, Message: Clone + 'a>(
        label: impl Into<String>,
        selected: bool,
        focused: bool,
        dirty: bool,
        close: Message,
    ) -> Element<'a, Message> {
        let label = label.into();
        tab_foundation(
            label.clone(),
            label,
            TabLevel::Content,
            selected,
            focused,
            dirty,
            None,
            true,
            close,
        )
    }
}

pub fn resolved_tab_width(label: &str, level: TabLevel, dirty: bool) -> f32 {
    let contract = InteractiveItemStyle::for_tab(level);
    let (max_label_width, trailing_inset) = match level {
        TabLevel::Workspace => (Metrics::TAB_LABEL, Metrics::TAB_TRAILING_INSET),
        TabLevel::Content => (
            Metrics::CONTENT_TAB_LABEL,
            Metrics::CONTENT_TAB_TRAILING_INSET,
        ),
    };
    let label = if dirty {
        format!("{label} •")
    } else {
        label.to_owned()
    };
    let inset = contract.content_inset.value() * 2.0;
    let label_width = (measure_ux_text(&label) + inset).min(max_label_width);
    label_width + Metrics::TAB_CLOSE + trailing_inset
}

pub fn resolved_tab_label(label: &str, level: TabLevel, dirty: bool) -> String {
    let contract = InteractiveItemStyle::for_tab(level);
    let max_label_width = match level {
        TabLevel::Workspace => Metrics::TAB_LABEL,
        TabLevel::Content => Metrics::CONTENT_TAB_LABEL,
    };
    let full_label = if dirty {
        format!("{label} •")
    } else {
        label.to_owned()
    };
    tab_label(
        &full_label,
        (max_label_width - contract.content_inset.value() * 2.0).max(0.0),
    )
}

// Preserve both the project name and distinguishing suffix in a crowded strip.
fn tab_label(label: &str, width: f32) -> String {
    if measure_ux_text(label) <= width {
        return label.to_owned();
    }
    if let Some(hit) = TAB_LABEL_CACHE.with_borrow(|cache| cache.get(width, label)) {
        return hit;
    }
    let resolved = compact_tab_label(label, width);
    TAB_LABEL_CACHE.with_borrow_mut(|cache| cache.insert(width, label, resolved.clone()));
    resolved
}

fn compact_tab_label(label: &str, width: f32) -> String {
    let leaf = label
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(label);
    if measure_ux_text(leaf) <= width {
        return leaf.to_owned();
    }
    let units = UnicodeSegmentation::graphemes(leaf, true).collect::<Vec<_>>();
    let candidate = |n: usize| {
        let end = n / 2;
        format!(
            "{}…{}",
            units[..n - end].concat(),
            units[units.len() - end..].concat()
        )
    };
    let mut low = 0;
    let mut high = units.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        if measure_ux_text(&candidate(mid)) <= width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    candidate(low)
}

/// Upper bound on memoized text measurements / ellipsized labels. The set of
/// distinct labels a session renders is small; the cap only guards against
/// unbounded growth (e.g. many transient paths) by clearing the cache.
const TEXT_MEASURE_CACHE_CAPACITY: usize = 4096;

thread_local! {
    // Keyed by the f32 bits of the size / width, then by the text, so a
    // lookup borrows `&str` without allocating.
    static TEXT_WIDTH_CACHE: RefCell<TextCache<f32>> = RefCell::new(TextCache::default());
    static TAB_LABEL_CACHE: RefCell<TextCache<String>> = RefCell::new(TextCache::default());
    static LEADING_ELLIPSIZE_CACHE: RefCell<TextCache<String>> =
        RefCell::new(TextCache::default());
}

struct TextCache<V> {
    entries: HashMap<u32, HashMap<String, V>>,
    len: usize,
}

impl<V> Default for TextCache<V> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            len: 0,
        }
    }
}

impl<V: Clone> TextCache<V> {
    fn get(&self, metric: f32, text: &str) -> Option<V> {
        self.entries.get(&metric.to_bits())?.get(text).cloned()
    }

    fn insert(&mut self, metric: f32, text: &str, value: V) {
        if self.len >= TEXT_MEASURE_CACHE_CAPACITY {
            self.entries.clear();
            self.len = 0;
        }
        if self
            .entries
            .entry(metric.to_bits())
            .or_default()
            .insert(text.to_owned(), value)
            .is_none()
        {
            self.len += 1;
        }
    }
}

/// Ellipsizes `label` from the front so it fits in `max_width`.
///
/// Every view rebuild calls this for each visible tab / path label, and an
/// uncached call shapes one paragraph per grapheme. Results are memoized by
/// `(label, max_width)` so a rebuild with unchanged chrome does no shaping.
fn leading_ellipsize(label: &str, max_width: f32) -> String {
    if let Some(hit) = LEADING_ELLIPSIZE_CACHE.with_borrow(|cache| cache.get(max_width, label)) {
        return hit;
    }
    let resolved = leading_ellipsize_uncached(label, max_width);
    LEADING_ELLIPSIZE_CACHE
        .with_borrow_mut(|cache| cache.insert(max_width, label, resolved.clone()));
    resolved
}

fn leading_ellipsize_uncached(label: &str, max_width: f32) -> String {
    if measure_ux_text(label) <= max_width {
        return label.to_owned();
    }
    let graphemes = UnicodeSegmentation::graphemes(label, true).collect::<Vec<_>>();
    for start in 0..graphemes.len() {
        let candidate = format!("…{}", graphemes[start..].concat());
        if measure_ux_text(&candidate) <= max_width {
            return candidate;
        }
    }
    "…".to_owned()
}

fn measure_ux_text(content: &str) -> f32 {
    measure_ux_text_at(content, Typography::PRIMARY)
}

/// Measures the single-line width of `content` in the default UI font.
///
/// Shaping a paragraph runs the full cosmic-text pipeline, so widths are
/// memoized by `(content, size)`; the font, line height and shaping mode are
/// fixed for this helper and therefore not part of the key.
fn measure_ux_text_at(content: &str, size: f32) -> f32 {
    if let Some(width) = TEXT_WIDTH_CACHE.with_borrow(|cache| cache.get(size, content)) {
        return width;
    }
    let width = shape_ux_text_width(content, size);
    TEXT_WIDTH_CACHE.with_borrow_mut(|cache| cache.insert(size, content, width));
    width
}

fn shape_ux_text_width(content: &str, size: f32) -> f32 {
    let text = AdvancedText {
        content,
        font: iced::Font::DEFAULT,
        size: iced::Pixels(size),
        line_height: LineHeight::default(),
        bounds: iced::Size::new(f32::INFINITY, f32::INFINITY),
        align_x: TextAlignment::Left,
        align_y: iced::alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping: AdvancedWrapping::None,
    };
    let paragraph = <iced::Renderer as TextRenderer>::Paragraph::with_text(text);
    paragraph.min_width()
}

pub struct PaneContentNavigation;

impl PaneContentNavigation {
    pub fn view<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        container(content)
            .width(Length::Fill)
            .height(Metrics::HEADER)
            .align_y(Alignment::Center)
            .clip(true)
            .into()
    }
}

pub struct ReviewContext;

impl ReviewContext {
    pub fn view<'a, Message: 'a>(label: &'a str) -> Element<'a, Message> {
        container(
            text(label)
                .size(Typography::PRIMARY)
                .color(palette::text_muted())
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .height(Metrics::HEADER)
        .padding(Padding::from([0, Metrics::SPACE_3 as u16]))
        .align_y(Alignment::Center)
        .clip(true)
        .into()
    }
}

pub fn segment<'a, Message: Clone + 'a>(
    label: &'a str,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    let control = metrics::resolved().control;
    button(container(text(label).size(Typography::PRIMARY)).center(control))
        .on_press(message)
        .height(control)
        .width(Metrics::SEGMENT_WIDTH)
        .padding(0)
        .style(selection_style(SelectionRole::Segment, selected))
        .into()
}

pub struct SegmentSpec<'a, Message> {
    pub label: &'a str,
    pub selected: bool,
    pub message: Message,
}

pub struct SegmentedControl;

impl SegmentedControl {
    pub fn view<'a, Message: Clone + 'a>(
        segments: impl IntoIterator<Item = SegmentSpec<'a, Message>>,
    ) -> Element<'a, Message> {
        row(segments.into_iter().map(|segment_spec| {
            segment(
                segment_spec.label,
                segment_spec.selected,
                segment_spec.message,
            )
        }))
        .spacing(Metrics::SPACE_1)
        .align_y(Alignment::Center)
        .into()
    }
}

pub struct PreferenceSegmentedControl;

impl PreferenceSegmentedControl {
    pub fn view<'a, Message: Clone + 'a>(
        segments: impl IntoIterator<Item = SegmentSpec<'a, Message>>,
    ) -> Element<'a, Message> {
        let control = metrics::resolved().control;
        row(segments.into_iter().map(|segment_spec| {
            button(container(text(segment_spec.label).size(Typography::PRIMARY)).center(control))
                .on_press(segment_spec.message)
                .height(control)
                .width(Metrics::SEGMENT_WIDTH)
                .padding(0)
                .style(if segment_spec.selected {
                    palette::selected_preference_segment_button
                } else {
                    palette::preference_segment_button
                })
                .into()
        }))
        .spacing(Metrics::SPACE_1)
        .align_y(Alignment::Center)
        .into()
    }
}

pub struct ExclusiveModeSpec<'a, Message> {
    pub action: Option<crate::accessibility::Action>,
    pub icon: Icon,
    pub label: &'a str,
    pub selected: bool,
    pub message: Message,
}

pub struct ExclusiveModeControl;

impl ExclusiveModeControl {
    pub fn view<'a, Message: Clone + 'a>(
        modes: impl IntoIterator<Item = ExclusiveModeSpec<'a, Message>>,
    ) -> Element<'a, Message> {
        let inner_height = Metrics::CONTROL - Metrics::EXCLUSIVE_CONTROL_INSET * 2.0;
        let modes = row(modes.into_iter().map(|mode| {
            let content: Element<'a, Message> = tooltip(
                button(
                    container(mode.icon.text())
                        .width(Metrics::CONTROL)
                        .height(inner_height)
                        .center_x(Metrics::CONTROL)
                        .center_y(inner_height),
                )
                .on_press(mode.message)
                .width(Metrics::CONTROL)
                .height(inner_height)
                .padding(0)
                .style(selection_style(SelectionRole::Segment, mode.selected)),
                primitives::tooltip_surface(mode.label),
                tooltip::Position::Bottom,
            )
            .into();
            if let Some(action) = mode.action {
                crate::native_caret::accessible(mode.label, mode.selected, action, content)
            } else {
                content
            }
        }))
        .spacing(0)
        .height(inner_height)
        .align_y(Alignment::Center);

        container(modes)
            .height(Metrics::CONTROL)
            .padding(Metrics::EXCLUSIVE_CONTROL_INSET)
            .style(palette::exclusive_control_track)
            .into()
    }
}

pub struct InspectorModeControl;

impl InspectorModeControl {
    pub fn view<'a, Message: Clone + 'a>(
        files_selected: bool,
        files: Message,
        git: Message,
    ) -> Element<'a, Message> {
        ExclusiveModeControl::view([
            ExclusiveModeSpec {
                icon: Icon::Code,
                label: "Files",
                action: Some(crate::accessibility::Action::Command(
                    "inspector.files.show",
                )),
                selected: files_selected,
                message: files,
            },
            ExclusiveModeSpec {
                icon: Icon::Git,
                label: "Git",
                action: Some(crate::accessibility::Action::Command("inspector.git.show")),
                selected: !files_selected,
                message: git,
            },
        ])
    }
}

/// Semantic feature selector for the singleton Inspector. Only implemented
/// features are supplied to the shared exclusive-mode foundation.
pub struct InspectorFeatureSwitcher;

impl InspectorFeatureSwitcher {
    pub fn view<'a, Message: Clone + 'a>(
        selected_index: usize,
        files: Message,
        git: Message,
        agents: Message,
    ) -> Element<'a, Message> {
        ExclusiveModeControl::view([
            ExclusiveModeSpec {
                icon: Icon::Code,
                label: "Files",
                action: Some(crate::accessibility::Action::Command(
                    "inspector.files.show",
                )),
                selected: selected_index == 0,
                message: files,
            },
            ExclusiveModeSpec {
                icon: Icon::Git,
                label: "Git",
                action: Some(crate::accessibility::Action::Command("inspector.git.show")),
                selected: selected_index == 1,
                message: git,
            },
            ExclusiveModeSpec {
                icon: Icon::Agent,
                label: "Agent Sessions",
                action: Some(crate::accessibility::Action::Command(
                    "inspector.agent-sessions.show",
                )),
                selected: selected_index == 2,
                message: agents,
            },
        ])
    }
}

pub struct MarkdownPresentationControl;

impl MarkdownPresentationControl {
    pub fn view<'a, Message: Clone + 'a>(
        scope: Option<crate::workspace::EditorViewScope>,
        raw_selected: bool,
        raw: Message,
        preview: Message,
    ) -> Element<'a, Message> {
        ExclusiveModeControl::view([
            ExclusiveModeSpec {
                icon: Icon::Code,
                label: "Edit Raw",
                action: scope.map(|scope| crate::accessibility::Action::Markdown(scope, false)),
                selected: raw_selected,
                message: raw,
            },
            ExclusiveModeSpec {
                icon: Icon::Preview,
                label: "Preview Markdown",
                action: scope.map(|scope| crate::accessibility::Action::Markdown(scope, true)),
                selected: !raw_selected,
                message: preview,
            },
        ])
    }
}

pub struct TitlebarActionCluster;

impl TitlebarActionCluster {
    pub fn view<'a, Message: 'a>(
        actions: impl IntoIterator<Item = Element<'a, Message>>,
    ) -> Element<'a, Message> {
        row(actions)
            .spacing(Metrics::CONTROL_INLINE_GAP)
            .height(Metrics::HEADER)
            .align_y(Alignment::Center)
            .into()
    }
}

pub struct CanvasToolbar;

impl CanvasToolbar {
    pub fn view<'a, Message: 'a>(
        actions: impl IntoIterator<Item = Element<'a, Message>>,
    ) -> Element<'a, Message> {
        primitives::surface(
            row(actions)
                .spacing(Metrics::SPACE_1)
                .align_y(Alignment::Center),
            SurfaceStyle::default()
                .tone(SurfaceTone::Menu)
                .border(BorderRole::Strong)
                .radius(RadiusRole::Overlay)
                .padding(PaddingRole::Control)
                .alignment(ContentAlignment::Center),
        )
    }
}

pub struct DocumentRow;

impl DocumentRow {
    pub fn view<'a, Message: 'a>(
        relative_path: &Path,
        primary_width: f32,
        focused: bool,
        actions: impl IntoIterator<Item = Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let row_height = primitives::StructuralRowRole::DocumentBar.height();
        let (directory, filename, full_path) = Self::path_labels(relative_path, primary_width);
        let path = tooltip(
            container(
                row![
                    text(directory)
                        .size(Typography::PRIMARY)
                        .color(palette::text_muted())
                        .wrapping(Wrapping::None),
                    text(filename)
                        .size(Typography::PRIMARY)
                        .color(palette::color(palette::workbench().text_primary))
                        .wrapping(Wrapping::None),
                ]
                .spacing(0)
                .width(Length::Fill)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .align_x(Alignment::Start)
            .clip(true),
            primitives::tooltip_surface(full_path),
            tooltip::Position::Bottom,
        );
        let content = row![
            container(path).width(Length::Fill).clip(true),
            row(actions)
                .spacing(Metrics::SPACE_1)
                .align_y(Alignment::Center),
        ]
        .spacing(Metrics::SPACE_2)
        .align_y(Alignment::Center);
        container(content)
            .width(Length::Fill)
            .height(row_height)
            .padding(Padding::from([0, Metrics::SPACE_3 as u16]))
            .align_y(Alignment::Center)
            .clip(true)
            .style(move |_| palette::document_header(focused))
            .into()
    }

    fn path_labels(relative_path: &Path, primary_width: f32) -> (String, String, String) {
        let full_path = relative_path.to_string_lossy().into_owned();
        let filename = relative_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&full_path)
            .to_owned();
        let directory = relative_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| {
                if primary_width < Metrics::DOCUMENT_PATH_COMPACT_WIDTH
                    || full_path.chars().count() > Metrics::PATH_DISPLAY_MAX_CHARS
                {
                    "… / ".to_owned()
                } else {
                    let components = parent
                        .components()
                        .map(|component| component.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join(" / ");
                    format!("{components} / ")
                }
            })
            .unwrap_or_default();
        (directory, filename, full_path)
    }
}

pub struct UtilitySection;

impl UtilitySection {
    pub fn view<'a, Message: 'a>(
        title: &'a str,
        content: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        primitives::surface(
            column![
                text(title)
                    .size(Typography::METADATA)
                    .color(palette::text_muted()),
                content.into(),
            ]
            .spacing(Metrics::SPACE_2),
            SurfaceStyle::default()
                .tone(SurfaceTone::Panel)
                .border(BorderRole::Subtle)
                .radius(RadiusRole::Structural)
                .padding(PaddingRole::Panel)
                .alignment(ContentAlignment::TopLeading),
        )
    }
}

#[cfg(test)]
mod document_row_tests {
    use super::*;

    #[test]
    fn path_prefix_collapses_without_duplicating_the_filename() {
        let path = Path::new("artifacts/ux-refresh/design-system-spec.md");
        let (wide_directory, wide_filename, full_path) =
            DocumentRow::path_labels(path, Metrics::DOCUMENT_PATH_COMPACT_WIDTH);
        assert_eq!(wide_directory, "artifacts / ux-refresh / ");
        assert_eq!(wide_filename, "design-system-spec.md");
        assert_eq!(full_path, "artifacts/ux-refresh/design-system-spec.md");

        let (compact_directory, compact_filename, _) =
            DocumentRow::path_labels(path, Metrics::DOCUMENT_PATH_COMPACT_WIDTH - 1.0);
        assert_eq!(compact_directory, "… / ");
        assert_eq!(compact_filename, wide_filename);
    }

    #[test]
    fn root_files_do_not_reserve_an_empty_directory_column() {
        let (directory, filename, full_path) =
            DocumentRow::path_labels(Path::new("README.md"), Metrics::GALLERY_MAX_WIDTH);
        assert!(directory.is_empty());
        assert_eq!(filename, "README.md");
        assert_eq!(full_path, filename);
    }
}

pub struct CollapsedProjectButton;

impl CollapsedProjectButton {
    pub fn view<'a, Message: Clone + 'a>(
        label: String,
        tooltip_label: &'a str,
        selected: bool,
        message: Message,
    ) -> Element<'a, Message> {
        tooltip(
            button(container(text(label).size(Typography::PRIMARY)).center(Metrics::CONTROL))
                .on_press(message)
                .width(Metrics::CONTROL)
                .height(Metrics::CONTROL)
                .padding(0)
                .style(selection_style(SelectionRole::Segment, selected)),
            primitives::tooltip_surface(tooltip_label),
            tooltip::Position::Right,
        )
        .into()
    }
}

pub struct ProjectRailFooter;

impl ProjectRailFooter {
    pub fn view<'a, Message: Clone + 'a>(message: Message) -> Element<'a, Message> {
        let gear = crate::native_caret::accessible(
            "Preferences",
            false,
            crate::accessibility::Action::Command("application.preferences.open"),
            icon_button_above(Icon::Settings, "Preferences", message),
        );
        container(gear)
            .width(Length::Fill)
            .height(Metrics::STATUS)
            .padding([0.0, Metrics::RAIL_COLLAPSED_INSET])
            .align_y(Alignment::Center)
            .into()
    }
}

pub struct ProjectRailHeader;

impl ProjectRailHeader {
    pub fn view<'a, Message: Clone + 'a>(
        add: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let mut header = row![
            Icon::Folders.text(),
            text("Projects").size(Typography::TITLE).width(Length::Fill)
        ]
        .align_y(Alignment::Center)
        .spacing(Metrics::SPACE_2);
        if let Some(add) = add {
            header = header.push(add);
        }
        primitives::project_rail_header(
            container(header)
                .width(Length::Fill)
                .padding(Padding::from([0, Metrics::SPACE_3 as u16])),
        )
    }
}

pub struct ProjectRail;

impl ProjectRail {
    pub fn terminal<'a, Message: Clone + 'a>(
        activity: Option<&'static str>,
        collapsed: bool,
        selected: bool,
        message: Message,
    ) -> Element<'a, Message> {
        let content: Element<'a, Message> = if collapsed {
            container(Icon::Terminal.text())
                .center(Metrics::CONTROL)
                .into()
        } else {
            row![
                Icon::Terminal.text(),
                text(activity.map_or_else(|| "Terminal".to_string(), |s| format!("Terminal  {s}")))
                    .size(Typography::TITLE)
            ]
            .align_y(Alignment::Center)
            .spacing(Metrics::SPACE_2)
            .width(Length::Fill)
            .height(Metrics::CONTROL)
            .padding([0, Metrics::SPACE_1 as u16])
            .into()
        };
        let action = button(content)
            .padding(0)
            .on_press(message)
            .style(selection_style(SelectionRole::Segment, selected));
        if collapsed {
            return container(tooltip(
                action,
                primitives::tooltip_surface("Terminal"),
                tooltip::Position::Right,
            ))
            .center_x(Length::Fill)
            .padding(Padding::default().top(Metrics::RAIL_COLLAPSED_INSET))
            .into();
        }
        primitives::project_rail_header(
            container(action)
                .width(Length::Fill)
                .padding([0, Metrics::SPACE_2 as u16]),
        )
    }

    pub fn view<'a, Message: Clone + 'a>(
        body: impl Into<Element<'a, Message>>,
        footer: impl Into<Element<'a, Message>>,
        collapsed: bool,
    ) -> Element<'a, Message> {
        let width = if collapsed {
            Metrics::RAIL_COLLAPSED
        } else {
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT
        };
        Self::view_at_width(None, None, body, footer, width)
    }

    pub fn view_at_width<'a, Message: Clone + 'a>(
        terminal: Option<Element<'a, Message>>,
        new_project: Option<Message>,
        body: impl Into<Element<'a, Message>>,
        footer: impl Into<Element<'a, Message>>,
        width: f32,
    ) -> Element<'a, Message> {
        let collapsed = width <= Metrics::RAIL_COLLAPSED;
        let body: Element<'a, Message> = if collapsed {
            container(body.into())
                .width(width)
                .height(Length::Fill)
                .padding(Padding::from([Metrics::RAIL_COLLAPSED_INSET as u16, 0]))
                .align_x(Alignment::Center)
                .into()
        } else {
            container(body.into())
                .width(width)
                .height(Length::Fill)
                .into()
        };
        let mut content = column![].spacing(0).width(width);
        if let Some(terminal) = terminal {
            content = content.push(terminal);
        }
        let add = new_project.map(|message| {
            crate::native_caret::accessible(
                "Open Project Picker",
                false,
                crate::accessibility::Action::Command("project.open"),
                icon_button(Icon::Add, "New Project — open the project picker", message),
            )
        });
        if !collapsed {
            content = content.push(ProjectRailHeader::view(add));
        } else if let Some(add) = add {
            content = content.push(container(add).center_x(Length::Fill));
        }
        content = content.push(body).push(container(footer).width(width));
        container(primitives::surface(
            content,
            SurfaceStyle::default()
                .tone(SurfaceTone::Chrome)
                .border(BorderRole::None)
                .radius(RadiusRole::Structural)
                .alignment(ContentAlignment::TopLeading),
        ))
        .width(width)
        .height(Length::Fill)
        .clip(true)
        .into()
    }
}

pub fn list_row<'a, Message: Clone + 'a>(
    label: String,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    list_row_with_icon(Icon::File, label, selected, message)
}

pub struct GitUtilityFileActions<Message> {
    pub stage: Option<Message>,
    pub unstage: Option<Message>,
    pub discard: Option<Message>,
    pub delete: Option<Message>,
    pub open: Message,
    pub mutations_enabled: bool,
}

fn git_utility_path_width(available_width: f32) -> f32 {
    let action_count = 3.0;
    let actions_width =
        Metrics::CONTROL * action_count + Metrics::CONTROL_INLINE_GAP * (action_count - 1.0);
    (available_width - actions_width - Metrics::SPACE_2 * 3.0 - Metrics::SELECTION_INDICATOR)
        .max(0.0)
}

pub fn git_utility_file_row<'a, Message: Clone + 'a>(
    path: String,
    selected: bool,
    select: Message,
    actions: GitUtilityFileActions<Message>,
) -> Element<'a, Message> {
    let action_count = 3.0;
    let actions_width =
        Metrics::CONTROL * action_count + Metrics::CONTROL_INLINE_GAP * (action_count - 1.0);
    let GitUtilityFileActions {
        stage,
        unstage,
        discard,
        delete,
        open,
        mutations_enabled,
    } = actions;
    responsive(move |size| {
        let path_width = git_utility_path_width(size.width);
        let display_path = leading_ellipsize(&path, path_width);
        let primary: Element<'_, Message> = if let Some(message) = unstage.clone() {
            embedded_icon_button_guarded(
                EmbeddedActionRole::ItemTrailing,
                Icon::Unstage,
                "Unstage file",
                false,
                mutations_enabled,
                message,
            )
        } else if let Some(message) = stage.clone() {
            embedded_icon_button_guarded(
                EmbeddedActionRole::ItemTrailing,
                Icon::Stage,
                "Stage file",
                false,
                mutations_enabled,
                message,
            )
        } else {
            container(space().width(Metrics::CONTROL))
                .width(Metrics::CONTROL)
                .into()
        };
        let destructive: Element<'_, Message> = if let Some(message) = delete.clone() {
            embedded_icon_button_guarded(
                EmbeddedActionRole::ItemDestructive,
                Icon::Trash,
                "Delete untracked file",
                false,
                mutations_enabled,
                message,
            )
        } else if let Some(message) = discard.clone() {
            embedded_icon_button_guarded(
                EmbeddedActionRole::ItemDestructive,
                Icon::Discard,
                "Revert all file changes",
                false,
                mutations_enabled,
                message,
            )
        } else {
            container(space().width(Metrics::CONTROL))
                .width(Metrics::CONTROL)
                .into()
        };
        let open = embedded_icon_button(
            EmbeddedActionRole::ItemTrailing,
            Icon::Code,
            "Open in editor",
            false,
            open.clone(),
        );
        let trailing = row![primary, destructive, open]
            .spacing(Metrics::CONTROL_INLINE_GAP)
            .align_y(Alignment::Center)
            .width(actions_width);
        InteractiveListItem::view_at_height_with_trailing_width(
            tooltip(
                container(
                    text(display_path)
                        .size(Typography::SECONDARY)
                        .width(path_width)
                        .wrapping(Wrapping::None),
                )
                .width(path_width)
                .clip(true),
                primitives::tooltip_surface(path.clone()),
                tooltip::Position::Left,
            )
            .into(),
            Some(trailing.into()),
            actions_width,
            ItemState {
                interaction: InteractionState::default(),
                selected,
                expanded: false,
                pointer_feedback_blocked: false,
            },
            InteractiveItemStyle {
                selection_inset: InsetRole::Flush,
                content_inset: InsetRole::Compact,
                corners: CornerStyle::all(RadiusRole::Structural),
                indicator: SelectionIndicatorRole::LeadingAccent,
                idle_tone: None,
            },
            SelectionRole::ListRow,
            select.clone(),
            Metrics::GIT_UTILITY_ROW,
        )
    })
    .into()
}

pub struct GitReviewFileActions<Message> {
    pub stage: Option<Message>,
    pub unstage: Option<Message>,
    pub discard: Option<Message>,
    pub delete: Option<Message>,
    pub open: Message,
    pub mutations_enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GitReviewHeaderGeometry {
    path_width: f32,
    metadata_width: f32,
    trailing_width: f32,
}

fn git_review_header_geometry(
    available_width: f32,
    status: Option<&str>,
    added: usize,
    removed: usize,
    content_inset: f32,
) -> GitReviewHeaderGeometry {
    let added = format!("+{added}");
    let removed = format!("-{removed}");
    let metadata_items = 2 + usize::from(status.is_some());
    let metadata_width = status
        .map_or(0.0, |label| measure_ux_text_at(label, Typography::METADATA))
        + measure_ux_text_at(&added, Typography::METADATA)
        + measure_ux_text_at(&removed, Typography::METADATA)
        + Metrics::SPACE_2 * metadata_items.saturating_sub(1) as f32;
    let trailing_width = metadata_width
        + Metrics::GIT_REVIEW_METADATA_ACTION_GAP
        + Metrics::GIT_REVIEW_ACTIONS_WIDTH;
    let structural_width = trailing_width + content_inset * 3.0 + Metrics::ICON + Metrics::SPACE_2;
    let path_width = (available_width - structural_width)
        .max(0.0)
        .min(Metrics::DOCUMENT_PATH_COMPACT_WIDTH);

    GitReviewHeaderGeometry {
        path_width,
        metadata_width,
        trailing_width,
    }
}

pub fn git_review_file_header<'a, Message: Clone + 'a>(
    path: String,
    available_width: f32,
    status: Option<String>,
    added: usize,
    removed: usize,
    expanded: bool,
    selected: bool,
    toggle_message: Message,
    actions: GitReviewFileActions<Message>,
) -> Element<'a, Message> {
    let contract = InteractiveItemStyle {
        selection_inset: InsetRole::Flush,
        content_inset: InsetRole::Compact,
        corners: CornerStyle {
            radius: RadiusRole::Structural,
            mask: CornerMask::ALL,
        },
        indicator: SelectionIndicatorRole::LeadingAccent,
        idle_tone: Some(SurfaceTone::Panel),
    };
    let geometry = git_review_header_geometry(
        available_width,
        status.as_deref(),
        added,
        removed,
        contract.content_inset.value(),
    );
    let mut metadata: Vec<Element<'_, Message>> = Vec::with_capacity(3);
    if let Some(label) = status {
        metadata.push(
            text(label)
                .size(Typography::METADATA)
                .color(palette::text_muted())
                .into(),
        );
    }
    metadata.push(
        text(format!("+{added}"))
            .size(Typography::METADATA)
            .color(palette::git_added_text())
            .into(),
    );
    metadata.push(
        text(format!("-{removed}"))
            .size(Typography::METADATA)
            .color(palette::git_removed_text())
            .into(),
    );
    let metadata = container(
        row(metadata)
            .spacing(Metrics::SPACE_2)
            .align_y(Alignment::Center),
    )
    .width(geometry.metadata_width)
    .align_x(Alignment::End);
    let path_label = leading_ellipsize(&path, geometry.path_width);
    let path_label = tooltip(
        container(
            text(path_label)
                .size(Typography::PRIMARY)
                .width(geometry.path_width)
                .wrapping(iced::widget::text::Wrapping::None),
        )
        .width(geometry.path_width)
        .clip(true),
        primitives::tooltip_surface(path),
        tooltip::Position::Bottom,
    );
    let content = row![
        if expanded {
            Icon::ChevronDown.text()
        } else {
            Icon::ChevronRight.text()
        },
        path_label,
        space().width(Length::Fill),
    ]
    .spacing(Metrics::SPACE_2)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    let mut trailing_actions: Vec<Element<'_, Message>> =
        Vec::with_capacity(Metrics::GIT_REVIEW_ACTION_COUNT as usize);
    if let Some(message) = actions.unstage {
        trailing_actions.push(embedded_icon_button_guarded(
            EmbeddedActionRole::ItemTrailing,
            Icon::Unstage,
            "Unstage file",
            false,
            actions.mutations_enabled,
            message,
        ));
    } else if let Some(message) = actions.stage {
        trailing_actions.push(embedded_icon_button_guarded(
            EmbeddedActionRole::ItemTrailing,
            Icon::Stage,
            "Stage file",
            false,
            actions.mutations_enabled,
            message,
        ));
    }
    if let Some(message) = actions.discard {
        trailing_actions.push(embedded_icon_button_guarded(
            EmbeddedActionRole::ItemDestructive,
            Icon::Discard,
            "Revert all file changes",
            false,
            actions.mutations_enabled,
            message,
        ));
    } else if let Some(message) = actions.delete {
        trailing_actions.push(embedded_icon_button_guarded(
            EmbeddedActionRole::ItemDestructive,
            Icon::Trash,
            "Delete untracked file",
            false,
            actions.mutations_enabled,
            message,
        ));
    }
    trailing_actions.push(embedded_icon_button(
        EmbeddedActionRole::ItemTrailing,
        Icon::Code,
        "Open in editor",
        false,
        actions.open,
    ));
    let trailing = container(
        row(trailing_actions)
            .spacing(Metrics::CONTROL_INLINE_GAP)
            .align_y(Alignment::Center),
    )
    .width(Metrics::GIT_REVIEW_ACTIONS_WIDTH)
    .align_x(Alignment::End);
    let trailing = row![metadata, trailing]
        .spacing(Metrics::GIT_REVIEW_METADATA_ACTION_GAP)
        .align_y(Alignment::Center)
        .width(geometry.trailing_width);
    InteractiveListItem::view_at_height_with_trailing_width(
        content.into(),
        Some(trailing.into()),
        geometry.trailing_width,
        ItemState {
            interaction: InteractionState::default(),
            selected,
            expanded: false,
            pointer_feedback_blocked: false,
        },
        contract,
        SelectionRole::ListRow,
        toggle_message,
        Metrics::GIT_REVIEW_HEADER,
    )
}

pub fn list_row_with_icon<'a, Message: Clone + 'a>(
    icon: Icon,
    label: String,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    list_row_with_icon_state(
        icon,
        label,
        if selected {
            ListRowState::Selected
        } else {
            ListRowState::Idle
        },
        message,
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListRowState {
    #[default]
    Idle,
    Selected,
    Focused,
}

impl ListRowState {
    pub const fn resolve(focused: bool, selected: bool) -> Self {
        if focused {
            Self::Focused
        } else if selected {
            Self::Selected
        } else {
            Self::Idle
        }
    }
}

fn list_row_state_style(state: ListRowState) -> ButtonStyle {
    match state {
        ListRowState::Idle => palette::structural_button,
        ListRowState::Selected => palette::selected_structural_button,
        ListRowState::Focused => palette::focused_structural_button,
    }
}

pub fn list_row_with_icon_state<'a, Message: Clone + 'a>(
    icon: Icon,
    label: String,
    state: ListRowState,
    message: Message,
) -> Element<'a, Message> {
    let dense_row = metrics::resolved().dense_row;
    button(
        container(
            row![icon.text(), text(label).size(Typography::PRIMARY)]
                .spacing(Metrics::SPACE_2)
                .align_y(Alignment::Center),
        )
        .height(dense_row)
        .center_y(dense_row),
    )
    .on_press(message)
    .height(dense_row)
    .width(Length::Fill)
    .padding(Padding::from([0, Metrics::SPACE_2 as u16]))
    .style(list_row_state_style(state))
    .into()
}

pub fn file_tree_row<'a, Message: Clone + 'a>(
    label: String,
    icon: Icon,
    depth: usize,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    expandable_tree_row(
        label,
        icon,
        depth,
        if selected {
            ListRowState::Selected
        } else {
            ListRowState::Idle
        },
        message,
    )
}

pub fn expandable_tree_row<'a, Message: Clone + 'a>(
    label: String,
    icon: Icon,
    depth: usize,
    state: ListRowState,
    message: Message,
) -> Element<'a, Message> {
    let dense_row = metrics::resolved().dense_row;
    button(
        container(
            row![icon.text(), text(label).size(Typography::PRIMARY)]
                .spacing(Metrics::SPACE_2)
                .align_y(Alignment::Center),
        )
        .height(dense_row)
        .center_y(dense_row),
    )
    .on_press(message)
    .height(dense_row)
    .width(Length::Fill)
    .padding(Padding::from([
        0,
        (Metrics::SPACE_2 + depth.min(Metrics::TREE_MAX_DEPTH) as f32 * Metrics::TREE_INDENT)
            as u16,
    ]))
    .style(list_row_state_style(state))
    .into()
}

pub fn toast<'a, Message: Clone + 'a>(
    message: &'a str,
    error: bool,
    dismiss: Message,
) -> Element<'a, Message> {
    let mut content = row![].spacing(Metrics::SPACE_2).align_y(Alignment::Center);
    if error {
        content = content.push(
            Icon::Alert
                .text()
                .color(palette::color(palette::diagnostics().error_foreground)),
        );
    }
    container(
        content
            .push(
                text(message)
                    .size(Typography::SECONDARY)
                    .width(Length::Fill),
            )
            .push(icon_button(Icon::Close, "Dismiss notification", dismiss)),
    )
    .width(Metrics::TOAST_WIDTH)
    .padding(Metrics::SPACE_2)
    .style(palette::toast)
    .into()
}

pub fn pinned_panel<'a, Message: 'a>(
    content: Element<'a, Message>,
    width: f32,
) -> Element<'a, Message> {
    container(content)
        .width(width)
        .height(Length::Fill)
        .style(palette::mantle)
        .into()
}

pub struct DrawerSurface;

impl DrawerSurface {
    pub fn view<'a, Message: 'a>(
        content: Element<'a, Message>,
        width: f32,
        edge: DrawerEdge,
    ) -> Element<'a, Message> {
        stack![
            container(content)
                .width(width)
                .height(Length::Fill)
                .style(move |_| palette::drawer_surface(edge)),
            container(
                container("")
                    .width(Length::Fill)
                    .height(Metrics::HAIRLINE)
                    .style(palette::separator),
            )
            .width(width)
            .height(Length::Fill)
            .align_top(Length::Fill),
        ]
        .width(width)
        .height(Length::Fill)
        .into()
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetRect {
    pub x: f32,
    pub width: f32,
}

#[cfg(test)]
impl TargetRect {
    pub fn end(self) -> f32 {
        self.x + self.width
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.end() && other.x < self.end()
    }
}

#[cfg(test)]
pub fn tab_targets(origin: f32, tab_count: usize) -> (Vec<(TargetRect, TargetRect)>, TargetRect) {
    let mut x = origin;
    let mut tabs = Vec::with_capacity(tab_count);
    for _ in 0..tab_count {
        let label = TargetRect {
            x,
            width: Metrics::TAB_LABEL,
        };
        x = label.end();
        let close = TargetRect {
            x,
            width: Metrics::TAB_CLOSE,
        };
        x = close.end() + Metrics::TAB_TRAILING_INSET + Metrics::TAB_GAP;
        tabs.push((label, close));
    }
    (
        tabs,
        TargetRect {
            x,
            width: Metrics::CONTROL,
        },
    )
}

#[cfg(test)]
pub fn project_row_targets(origin: f32, total_width: f32) -> (TargetRect, TargetRect) {
    let inset = InteractiveItemStyle::PROJECT_ROW.content_inset.value();
    let menu = TargetRect {
        x: origin + total_width - inset - Metrics::CONTROL,
        width: Metrics::CONTROL,
    };
    let select = TargetRect {
        x: origin,
        width: menu.x - origin,
    };
    (select, menu)
}

#[cfg(test)]
pub fn project_row_selection_target(origin: f32, total_width: f32) -> TargetRect {
    let inset = InteractiveItemStyle::PROJECT_ROW.selection_inset.value();
    TargetRect {
        x: origin + inset,
        width: total_width - inset * 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memoized_text_measurement_matches_fresh_shaping() {
        let label = "…/crates/ultra-terminal-iced/src/ui/controls.rs";
        for size in [Typography::PRIMARY, Typography::METADATA] {
            let fresh = shape_ux_text_width(label, size);
            assert_eq!(measure_ux_text_at(label, size), fresh);
            assert_eq!(measure_ux_text_at(label, size), fresh);
        }
        for width in [40.0, 120.0, 400.0] {
            let fresh = leading_ellipsize_uncached(label, width);
            assert_eq!(leading_ellipsize(label, width), fresh);
            assert_eq!(leading_ellipsize(label, width), fresh);
        }
    }

    #[test]
    fn text_cache_is_bounded() {
        let mut cache = TextCache::default();
        for index in 0..=TEXT_MEASURE_CACHE_CAPACITY {
            cache.insert(12.0, &index.to_string(), index);
        }
        assert!(cache.len <= TEXT_MEASURE_CACHE_CAPACITY);
        assert_eq!(
            cache.get(12.0, &TEXT_MEASURE_CACHE_CAPACITY.to_string()),
            Some(TEXT_MEASURE_CACHE_CAPACITY)
        );
    }

    #[test]
    #[cfg(feature = "ultra-themes")]
    fn branded_chrome_reuses_one_image_resource_identity() {
        assert_eq!(brand_mark_handle(), brand_mark_handle());
    }

    #[test]
    fn tab_targets_are_disjoint_and_meet_minimum_size() {
        let (tabs, add) = tab_targets(0.0, 25);
        for (index, (label, close)) in tabs.iter().enumerate() {
            assert!(label.width >= 28.0);
            assert_eq!(close.width, Metrics::CONTROL);
            assert!(!label.overlaps(*close));
            assert_eq!(label.end(), close.x);
            let next_x = tabs
                .get(index + 1)
                .map_or(add.x, |(next_label, _)| next_label.x);
            assert_eq!(
                close.end() + Metrics::TAB_TRAILING_INSET + Metrics::TAB_GAP,
                next_x
            );
        }
        assert!(add.width >= 28.0);
    }

    #[test]
    fn resolved_tab_width_is_intrinsic_and_clamped_to_the_existing_maximum() {
        let short = resolved_tab_width("ls", TabLevel::Workspace, false);
        let long = resolved_tab_width(
            "a terminal title that is intentionally much wider than the tab maximum",
            TabLevel::Workspace,
            false,
        );
        assert!(short < Metrics::TAB_WIDTH);
        assert_eq!(long, Metrics::TAB_WIDTH);
    }

    #[test]
    fn leading_ellipsis_preserves_the_meaningful_title_tail() {
        let result = leading_ellipsize(
            "/Users/alex/Development/ultra-terminal",
            measure_ux_text("…/ultra-terminal") + 1.0,
        );
        assert!(result.starts_with('…'));
        assert!(result.ends_with("ultra-terminal"));
    }

    #[test]
    fn git_review_metadata_aligns_before_the_fixed_action_cluster() {
        let geometry = git_review_header_geometry(
            560.0,
            Some("360 lines"),
            180,
            180,
            InsetRole::Compact.value(),
        );

        assert_eq!(
            geometry.trailing_width,
            geometry.metadata_width
                + Metrics::GIT_REVIEW_METADATA_ACTION_GAP
                + Metrics::GIT_REVIEW_ACTIONS_WIDTH
        );
        assert!(geometry.path_width > 0.0);
        assert!(geometry.metadata_width > measure_ux_text_at("-180", Typography::METADATA));
    }

    #[test]
    fn git_utility_path_yields_to_three_fixed_action_slots_at_live_width() {
        let available = 272.0;
        let path_width = git_utility_path_width(available);
        let action_width = Metrics::CONTROL * 3.0 + Metrics::CONTROL_INLINE_GAP * 2.0;

        assert!(path_width >= 0.0);
        assert_eq!(
            path_width + action_width + Metrics::SPACE_2 * 3.0 + Metrics::SELECTION_INDICATOR,
            available
        );
        assert!(
            leading_ellipsize(
                "notes with spaces/日本語/extraordinarily-long-review-file.md",
                path_width,
            )
            .starts_with('…')
        );
    }

    #[test]
    fn files_panel_width_is_bounded_by_shared_metrics() {
        assert!(Metrics::UTILITY_MIN <= Metrics::UTILITY_MAX);
    }

    #[test]
    fn project_row_and_menu_targets_are_disjoint() {
        let (select, menu) = project_row_targets(0.0, Metrics::PROJECT_RAIL_WIDTH_MAX);
        assert!(!select.overlaps(menu));
        assert_eq!(select.end(), menu.x);
        assert!(menu.width >= 28.0);
        assert_eq!(
            menu.end(),
            Metrics::PROJECT_RAIL_WIDTH_MAX
                - InteractiveItemStyle::PROJECT_ROW.content_inset.value()
        );
    }

    #[test]
    fn project_selection_fill_is_inset_at_every_configured_rail_width() {
        for width in [
            Metrics::PROJECT_RAIL_WIDTH_MIN,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            Metrics::PROJECT_RAIL_WIDTH_MAX,
        ] {
            assert_eq!(
                project_row_selection_target(0.0, width),
                TargetRect {
                    x: Metrics::SPACE_2,
                    width: width - 2.0 * Metrics::SPACE_2
                }
            );
        }
    }

    #[test]
    fn semantic_control_state_is_independent_from_pointer_interaction() {
        let toggle = ControlBehavior::Toggle { on: true };
        let active = InteractionState::from_button_status(button::Status::Active, false);
        let hovered = InteractionState::from_button_status(button::Status::Hovered, false);
        let pressed = InteractionState::from_button_status(button::Status::Pressed, true);

        assert_eq!(toggle, ControlBehavior::Toggle { on: true });
        assert_eq!(active, InteractionState::default());
        assert!(hovered.hovered);
        assert!(!hovered.pressed);
        assert!(pressed.pressed);
        assert!(pressed.focused);
    }

    #[test]
    fn list_row_focus_and_explicit_selection_remain_independent() {
        assert_eq!(ListRowState::resolve(false, false), ListRowState::Idle);
        assert_eq!(ListRowState::resolve(false, true), ListRowState::Selected);
        assert_eq!(ListRowState::resolve(true, false), ListRowState::Focused);
        assert_eq!(ListRowState::resolve(true, true), ListRowState::Focused);
    }

    #[test]
    fn animated_toggle_visual_clamps_to_normalized_progress() {
        assert_eq!(AnimatedToggleVisual::new(-1.0).progress(), 0.0);
        assert_eq!(AnimatedToggleVisual::new(0.5).progress(), 0.5);
        assert_eq!(AnimatedToggleVisual::new(2.0).progress(), 1.0);
    }

    #[test]
    fn status_menu_button_uses_dense_row_height_inside_status_bar() {
        assert_eq!(
            MenuButtonRole::Status.height(),
            metrics::resolved().dense_row.min(Metrics::STATUS)
        );
        assert!(MenuButtonRole::Status.height() <= Metrics::STATUS);
    }

    #[test]
    fn menu_button_state_keeps_open_focus_and_enabled_independent() {
        let state = MenuButtonState {
            open: true,
            focused: false,
            enabled: true,
        };
        assert!(state.open);
        assert!(!state.focused);
        assert!(state.enabled);
    }

    #[test]
    fn menu_button_tooltip_is_suppressed_while_its_menu_is_open() {
        assert!(menu_button_shows_hover_label(MenuButtonState::enabled(
            false
        )));
        assert!(!menu_button_shows_hover_label(MenuButtonState::enabled(
            true
        )));
    }

    #[test]
    fn embedded_action_tooltip_is_suppressed_while_its_menu_is_open() {
        assert!(embedded_action_shows_hover_label(false));
        assert!(!embedded_action_shows_hover_label(true));
    }

    #[test]
    fn guarded_embedded_actions_keep_the_active_visual_while_interaction_is_locked() {
        assert_eq!(
            guarded_action_status(button::Status::Disabled),
            button::Status::Active
        );
        assert_eq!(
            guarded_action_status(button::Status::Hovered),
            button::Status::Hovered
        );
        assert_eq!(
            guarded_action_status(button::Status::Pressed),
            button::Status::Pressed
        );
    }

    #[test]
    fn status_menu_button_truncates_the_label_before_fixed_adornments() {
        let label = leading_ellipsize(
            "/Users/alex/Development/ultra-terminal/crates/ultra-terminal-iced/src",
            MenuButtonRole::Status.label_max_width(),
        );
        assert!(label.starts_with('…'));
        assert!(measure_ux_text(&label) <= MenuButtonRole::Status.label_max_width());
    }
}

#[cfg(test)]
#[test]
fn narrow_tabs_keep_project_identity_and_the_distinguishing_suffix() {
    let width = measure_ux_text("alpha…42.rs");
    let name = tab_label("/path/to/alpha-implementation-42.rs", width);
    assert!(
        name.starts_with("al") && name.ends_with(".rs") && name.contains('…'),
        "{name}"
    );
    assert!(measure_ux_text(&name) <= width);
}
