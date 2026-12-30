use iced::widget::text::Wrapping;
use iced::widget::{container, row, space, stack, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use ultra_terminal_theme::WorkbenchPalette;

use crate::palette;

use super::metrics::{self, Metrics, ResolvedMetrics, Typography};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceTone {
    Base,
    Panel,
    Chrome,
    Raised,
    Menu,
    Tooltip,
    TabInactive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderRole {
    None,
    Subtle,
    Strong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadiusRole {
    Structural,
    Control,
    Overlay,
}

impl RadiusRole {
    pub const fn value(self) -> f32 {
        match self {
            Self::Structural => 0.0,
            Self::Control => Metrics::RADIUS_CONTROL,
            Self::Overlay => Metrics::RADIUS_OVERLAY,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CornerMask {
    pub top_left: bool,
    pub top_right: bool,
    pub bottom_right: bool,
    pub bottom_left: bool,
}

impl CornerMask {
    #[allow(dead_code)]
    pub const NONE: Self = Self {
        top_left: false,
        top_right: false,
        bottom_right: false,
        bottom_left: false,
    };
    pub const ALL: Self = Self {
        top_left: true,
        top_right: true,
        bottom_right: true,
        bottom_left: true,
    };
    pub const TOP: Self = Self {
        top_left: true,
        top_right: true,
        bottom_right: false,
        bottom_left: false,
    };
    #[allow(dead_code)]
    pub const BOTTOM: Self = Self {
        top_left: false,
        top_right: false,
        bottom_right: true,
        bottom_left: true,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CornerStyle {
    pub radius: RadiusRole,
    pub mask: CornerMask,
}

impl CornerStyle {
    pub const fn all(radius: RadiusRole) -> Self {
        Self {
            radius,
            mask: CornerMask::ALL,
        }
    }

    pub fn resolved(self) -> iced::border::Radius {
        let radius = self.radius.value();
        iced::border::Radius {
            top_left: if self.mask.top_left { radius } else { 0.0 },
            top_right: if self.mask.top_right { radius } else { 0.0 },
            bottom_right: if self.mask.bottom_right { radius } else { 0.0 },
            bottom_left: if self.mask.bottom_left { radius } else { 0.0 },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabLevel {
    Workspace,
    Content,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionRole {
    ProjectRow,
    WorkspaceTab,
    ContentTab,
    Segment,
    ListRow,
}

impl SelectionRole {
    pub const fn radius(self) -> RadiusRole {
        match self {
            Self::Segment => RadiusRole::Control,
            Self::ProjectRow | Self::WorkspaceTab | Self::ContentTab | Self::ListRow => {
                RadiusRole::Structural
            }
        }
    }
}

impl TabLevel {
    pub const fn selection(self) -> SelectionRole {
        match self {
            Self::Workspace => SelectionRole::WorkspaceTab,
            Self::Content => SelectionRole::ContentTab,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaddingRole {
    None,
    Control,
    Tooltip,
    Panel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum InsetRole {
    Flush,
    Compact,
    Standard,
    Spacious,
}

impl InsetRole {
    pub const fn value(self) -> f32 {
        match self {
            Self::Flush => 0.0,
            Self::Compact => Metrics::SPACE_2,
            Self::Standard => Metrics::SPACE_3,
            Self::Spacious => Metrics::SPACE_4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum SelectionIndicatorRole {
    None,
    LeadingAccent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbeddedActionRole {
    ItemTrailing,
    ItemDestructive,
    TabTrailing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawerEdge {
    Leading,
    Trailing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ElevationRole {
    Flat,
    Drawer,
    Tooltip,
    Popover,
    Modal,
    Toast,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InteractionState {
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemState {
    pub interaction: InteractionState,
    pub selected: bool,
    pub expanded: bool,
    pub pointer_feedback_blocked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InteractiveItemStyle {
    pub selection_inset: InsetRole,
    pub content_inset: InsetRole,
    pub corners: CornerStyle,
    pub indicator: SelectionIndicatorRole,
    pub idle_tone: Option<SurfaceTone>,
}

impl InteractiveItemStyle {
    pub const PROJECT_ROW: Self = Self {
        selection_inset: InsetRole::Compact,
        content_inset: InsetRole::Standard,
        corners: CornerStyle::all(RadiusRole::Overlay),
        indicator: SelectionIndicatorRole::None,
        idle_tone: None,
    };
    pub const AGENT_SESSION_ROW: Self = Self {
        selection_inset: InsetRole::Flush,
        content_inset: InsetRole::Standard,
        corners: CornerStyle::all(RadiusRole::Structural),
        indicator: SelectionIndicatorRole::LeadingAccent,
        idle_tone: None,
    };
    pub const WORKSPACE_TAB: Self = Self {
        selection_inset: InsetRole::Flush,
        content_inset: InsetRole::Standard,
        corners: CornerStyle::all(RadiusRole::Overlay),
        indicator: SelectionIndicatorRole::None,
        idle_tone: Some(SurfaceTone::TabInactive),
    };
    pub const CONTENT_TAB: Self = Self {
        selection_inset: InsetRole::Flush,
        content_inset: InsetRole::Standard,
        corners: CornerStyle::all(RadiusRole::Overlay),
        indicator: SelectionIndicatorRole::None,
        idle_tone: Some(SurfaceTone::TabInactive),
    };

    pub const fn for_tab(level: TabLevel) -> Self {
        match level {
            TabLevel::Workspace => Self::WORKSPACE_TAB,
            TabLevel::Content => Self::CONTENT_TAB,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentAlignment {
    TopLeading,
    Center,
    CenterLeading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextTone {
    Primary,
    Secondary,
    Muted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructuralRowRole {
    WindowTitlebar,
    ProjectRailHeader,
    PaneTabBar,
    ContentTabBar,
    DocumentBar,
    UtilityHeader,
    StatusBar,
    DenseRow,
}

impl StructuralRowRole {
    pub fn height(self) -> f32 {
        match self {
            Self::WindowTitlebar | Self::PaneTabBar => Metrics::HEADER,
            Self::ProjectRailHeader | Self::DocumentBar => {
                metrics::resolved().workspace_header_height()
            }
            Self::ContentTabBar => Metrics::HEADER,
            Self::UtilityHeader | Self::DenseRow => metrics::resolved().dense_row,
            Self::StatusBar => Metrics::STATUS,
        }
    }

    pub const fn alignment(self) -> ContentAlignment {
        ContentAlignment::CenterLeading
    }

    pub const fn tone(self) -> SurfaceTone {
        match self {
            Self::WindowTitlebar
            | Self::ProjectRailHeader
            | Self::DocumentBar
            | Self::UtilityHeader
            | Self::StatusBar => SurfaceTone::Chrome,
            Self::PaneTabBar | Self::ContentTabBar => SurfaceTone::TabInactive,
            Self::DenseRow => SurfaceTone::Panel,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructuralSeparatorAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceStyle {
    pub tone: SurfaceTone,
    pub border: BorderRole,
    pub corners: CornerStyle,
    pub elevation: ElevationRole,
    pub padding: PaddingRole,
    pub alignment: ContentAlignment,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        Self {
            tone: SurfaceTone::Panel,
            border: BorderRole::None,
            corners: CornerStyle::all(RadiusRole::Structural),
            elevation: ElevationRole::Flat,
            padding: PaddingRole::None,
            alignment: ContentAlignment::TopLeading,
        }
    }
}

impl SurfaceStyle {
    pub fn tone(mut self, tone: SurfaceTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn border(mut self, border: BorderRole) -> Self {
        self.border = border;
        self
    }

    pub fn radius(mut self, radius: RadiusRole) -> Self {
        self.corners = CornerStyle::all(radius);
        self
    }

    #[allow(dead_code)]
    pub fn corners(mut self, corners: CornerStyle) -> Self {
        self.corners = corners;
        self
    }

    #[allow(dead_code)]
    pub fn elevation(mut self, elevation: ElevationRole) -> Self {
        self.elevation = elevation;
        self
    }

    pub fn padding(mut self, padding: PaddingRole) -> Self {
        self.padding = padding;
        self
    }

    pub fn alignment(mut self, alignment: ContentAlignment) -> Self {
        self.alignment = alignment;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionPolicy {
    pub reduced: bool,
}

#[derive(Clone, Copy)]
pub struct UiContext {
    pub palette: WorkbenchPalette,
    pub metrics: ResolvedMetrics,
    pub typography: Typography,
    pub motion: MotionPolicy,
}

impl UiContext {
    pub fn current(reduced_motion: bool) -> Self {
        Self {
            palette: palette::workbench(),
            metrics: metrics::resolved(),
            typography: Typography,
            motion: MotionPolicy {
                reduced: reduced_motion,
            },
        }
    }
}

pub fn surface<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    contract: SurfaceStyle,
) -> Element<'a, Message> {
    surface_with_clipping(content, contract, true)
}

pub fn bordered_card_surface<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    contract: SurfaceStyle,
) -> Element<'a, Message> {
    if contract.border == BorderRole::None {
        return surface(content, contract);
    }

    let workbench = palette::workbench();
    let background = palette::surface_tone(contract.tone);
    let border_color = surface_border_color(contract.tone, contract.border, workbench);
    let corners = contract.corners.resolved();
    let inner_corners = inset_radius(corners, Metrics::HAIRLINE);
    let shadow = palette::elevation_shadow(contract.elevation);
    let padding = contract.padding.resolved();

    let mut inner = container(content)
        .padding(padding)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(Background::Color(palette::color(background))),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: inner_corners,
            },
            shadow: iced::Shadow::default(),
            text_color: None,
            snap: true,
        });
    match contract.alignment {
        ContentAlignment::TopLeading => {}
        ContentAlignment::Center => {
            inner = inner.align_x(Alignment::Center).align_y(Alignment::Center);
        }
        ContentAlignment::CenterLeading => {
            inner = inner.align_y(Alignment::Center);
        }
    }

    let base: Element<'_, Message> = container(inner)
        .padding(Metrics::HAIRLINE)
        .clip(false)
        .style(move |_| container::Style {
            background: Some(Background::Color(palette::color(background))),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: corners,
            },
            shadow,
            text_color: None,
            snap: true,
        })
        .into();
    let outline: Element<'_, Message> = container(space())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: None,
            border: Border {
                color: border_color,
                width: Metrics::HAIRLINE,
                radius: corners,
            },
            shadow: iced::Shadow::default(),
            text_color: None,
            snap: true,
        })
        .into();

    stack(vec![base, outline])
        .width(Length::Fill)
        .height(Length::Shrink)
        .clip(false)
        .into()
}

impl PaddingRole {
    fn resolved(self) -> iced::Padding {
        let metrics = metrics::resolved();
        match self {
            Self::None => iced::Padding::ZERO,
            Self::Control => metrics.control_gap.into(),
            Self::Tooltip => [metrics.control_gap * 0.5, metrics.control_gap].into(),
            Self::Panel => metrics.panel_padding.into(),
        }
    }
}

fn inset_radius(radius: iced::border::Radius, inset: f32) -> iced::border::Radius {
    iced::border::Radius {
        top_left: (radius.top_left - inset).max(0.0),
        top_right: (radius.top_right - inset).max(0.0),
        bottom_right: (radius.bottom_right - inset).max(0.0),
        bottom_left: (radius.bottom_left - inset).max(0.0),
    }
}

fn surface_with_clipping<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    contract: SurfaceStyle,
    clip: bool,
) -> Element<'a, Message> {
    let workbench = palette::workbench();
    let background = palette::surface_tone(contract.tone);
    let border = (
        surface_border_color(contract.tone, contract.border, workbench),
        if contract.border == BorderRole::None {
            0.0
        } else {
            Metrics::HAIRLINE
        },
    );
    let corners = contract.corners.resolved();
    let shadow = palette::elevation_shadow(contract.elevation);
    let padding = contract.padding.resolved();
    let mut surface = container(content)
        .padding(padding)
        .clip(clip)
        .style(move |_| container::Style {
            background: Some(Background::Color(palette::color(background))),
            border: Border {
                color: border.0,
                width: border.1,
                radius: corners,
            },
            shadow,
            text_color: None,
            snap: true,
        });
    match contract.alignment {
        ContentAlignment::TopLeading => {}
        ContentAlignment::Center => {
            surface = surface
                .align_x(Alignment::Center)
                .align_y(Alignment::Center);
        }
        ContentAlignment::CenterLeading => {
            surface = surface.align_y(Alignment::Center);
        }
    }
    surface.into()
}

fn surface_border_color(tone: SurfaceTone, role: BorderRole, workbench: WorkbenchPalette) -> Color {
    if role == BorderRole::None {
        return Color::TRANSPARENT;
    }
    let chrome = palette::chrome();
    palette::color(match tone {
        SurfaceTone::Menu => chrome.menu_border,
        SurfaceTone::Tooltip => chrome.tooltip_border,
        _ if role == BorderRole::Strong => workbench.border_strong,
        _ => workbench.border_subtle,
    })
}

pub fn structural_row<'a, Message: 'a>(
    role: StructuralRowRole,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    surface(
        container(content)
            .height(role.height())
            .width(Length::Fill)
            .align_y(Alignment::Center),
        SurfaceStyle::default()
            .tone(role.tone())
            .alignment(role.alignment()),
    )
}

pub fn window_titlebar<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    structural_row(StructuralRowRole::WindowTitlebar, content)
}

pub fn project_rail_header<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    surface(
        container(content)
            .height(StructuralRowRole::ProjectRailHeader.height())
            .width(Length::Fill)
            .align_y(Alignment::Center),
        SurfaceStyle::default()
            .tone(StructuralRowRole::ProjectRailHeader.tone())
            .alignment(StructuralRowRole::ProjectRailHeader.alignment()),
    )
}

pub fn pane_tab_bar<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    structural_row(StructuralRowRole::PaneTabBar, content)
}

pub fn content_tab_bar<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    structural_row(StructuralRowRole::ContentTabBar, content)
}

pub fn document_bar<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    structural_row(StructuralRowRole::DocumentBar, content)
}

pub fn utility_header<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    structural_row(StructuralRowRole::UtilityHeader, content)
}

pub fn dense_row<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    structural_row(StructuralRowRole::DenseRow, content)
}

pub fn structural_separator<'a, Message: 'a>(
    axis: StructuralSeparatorAxis,
) -> Element<'a, Message> {
    let separator = container("").style(palette::separator);
    match axis {
        StructuralSeparatorAxis::Horizontal => separator
            .width(Length::Fill)
            .height(Metrics::HAIRLINE)
            .into(),
        StructuralSeparatorAxis::Vertical => separator
            .width(Metrics::HAIRLINE)
            .height(Length::Fill)
            .into(),
    }
}

pub fn titlebar_slot<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    width: impl Into<Length>,
) -> Element<'a, Message> {
    container(content)
        .width(width)
        .height(StructuralRowRole::WindowTitlebar.height())
        .align_y(Alignment::Center)
        .clip(true)
        .into()
}

pub fn status_bar_cell<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    width: impl Into<Length>,
) -> Element<'a, Message> {
    let width = width.into();
    container(content)
        .width(width)
        .height(StructuralRowRole::StatusBar.height())
        .padding(Padding::from([0, Metrics::SPACE_3 as u16]))
        .align_y(Alignment::Center)
        .clip(true)
        .style(palette::crust)
        .into()
}

/// Paint the corner cutouts for each pane. The overlay has no pointer
/// interaction and never shrinks the pane or changes its coordinate system.
pub fn workspace_body<'a, Message: 'a>(
    body: Element<'a, Message>,
    mask: CornerMask,
) -> Element<'a, Message> {
    if mask == CornerMask::NONE {
        return body;
    }
    let corners = iced::widget::canvas(WorkspaceCorners(mask))
        .width(Length::Fill)
        .height(Length::Fill);
    stack![body, corners]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

struct WorkspaceCorners(CornerMask);

impl<Message> iced::widget::canvas::Program<Message> for WorkspaceCorners {
    type State = (
        iced::widget::canvas::Cache,
        std::cell::Cell<Option<(CornerMask, iced::Color)>>,
    );

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        _: &iced::Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::Point;
        use iced::widget::canvas::Path;
        let (w, h) = (bounds.width, bounds.height);
        let r = Metrics::WORKSPACE_RADIUS.min(w * 0.5).min(h * 0.5);
        if r <= 0.0 {
            return Vec::new();
        }
        let color = palette::color(palette::workbench().surface_chrome);
        let key = Some((self.0, color));
        if state.1.replace(key) != key {
            state.0.clear();
        }
        let shape = state.0.draw(renderer, bounds.size(), |frame| {
            let path = Path::new(|p| {
                for (enabled, x, y, dx, dy) in [
                    (self.0.top_left, 0.0, 0.0, r, r),
                    (self.0.top_right, w, 0.0, -r, r),
                    (self.0.bottom_left, 0.0, h, r, -r),
                    (self.0.bottom_right, w, h, -r, -r),
                ] {
                    if !enabled {
                        continue;
                    }
                    p.move_to(Point::new(x, y));
                    p.line_to(Point::new(x + dx, y));
                    // Cubic approximation to a quarter circle.
                    p.bezier_curve_to(
                        Point::new(x + dx * 0.447715, y),
                        Point::new(x, y + dy * 0.447715),
                        Point::new(x, y + dy),
                    );
                    p.close();
                }
            });
            frame.fill(&path, color);
        });
        vec![shape]
    }
}

pub fn bounded_region<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .into()
}

pub fn bounded_label<'a, Message: 'a>(
    label: impl Into<String>,
    tone: TextTone,
) -> Element<'a, Message> {
    let label = label.into();
    let color = match tone {
        TextTone::Primary => palette::color(palette::workbench().text_primary),
        TextTone::Secondary => palette::color(palette::workbench().text_secondary),
        TextTone::Muted => palette::color(palette::workbench().text_muted),
    };
    tooltip(
        container(
            text(label.clone())
                .size(Typography::PRIMARY)
                .color(color)
                .width(Length::Fill)
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .clip(true),
        tooltip_surface(label),
        tooltip::Position::Bottom,
    )
    .into()
}

pub fn tooltip_surface<'a, Message: 'a>(label: impl Into<String>) -> Element<'a, Message> {
    let text_color = palette::color(palette::chrome().tooltip_foreground);
    surface(
        text(label.into())
            .size(Typography::METADATA)
            .color(text_color),
        SurfaceStyle::default()
            .tone(SurfaceTone::Tooltip)
            .border(BorderRole::Subtle)
            .radius(RadiusRole::Overlay)
            .elevation(ElevationRole::Tooltip)
            .padding(PaddingRole::Tooltip)
            .alignment(ContentAlignment::CenterLeading),
    )
}

pub fn centered_group<'a, Message: 'a>(
    children: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    row(children)
        .spacing(metrics::resolved().control_gap)
        .align_y(Alignment::Center)
        .into()
}

pub struct OverlayHost<'a, Message> {
    layers: Vec<Element<'a, Message>>,
}

impl<'a, Message: 'a> OverlayHost<'a, Message> {
    pub fn new(base: impl Into<Element<'a, Message>>) -> Self {
        Self {
            layers: vec![base.into()],
        }
    }

    pub fn push(&mut self, layer: Option<Element<'a, Message>>) {
        if let Some(layer) = layer {
            self.layers.push(layer);
        }
    }

    pub fn finish(self) -> Element<'a, Message> {
        stack(self.layers).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_roles_match_the_approved_contract() {
        assert_eq!(RadiusRole::Structural.value(), 0.0);
        assert_eq!(RadiusRole::Control.value(), 4.0);
        assert_eq!(RadiusRole::Overlay.value(), 8.0);
    }

    #[test]
    fn tabs_and_lists_remain_structural_while_segments_are_controls() {
        assert_eq!(SelectionRole::ProjectRow.radius(), RadiusRole::Structural);
        assert_eq!(
            TabLevel::Workspace.selection().radius(),
            RadiusRole::Structural
        );
        assert_eq!(
            TabLevel::Content.selection().radius(),
            RadiusRole::Structural
        );
        assert_eq!(SelectionRole::ListRow.radius(), RadiusRole::Structural);
        assert_eq!(SelectionRole::Segment.radius(), RadiusRole::Control);
    }

    #[test]
    fn corner_masks_resolve_individual_edges() {
        let top = CornerStyle {
            radius: RadiusRole::Overlay,
            mask: CornerMask::TOP,
        }
        .resolved();
        assert_eq!(top.top_left, Metrics::RADIUS_OVERLAY);
        assert_eq!(top.top_right, Metrics::RADIUS_OVERLAY);
        assert_eq!(top.bottom_right, 0.0);
        assert_eq!(top.bottom_left, 0.0);
    }

    #[test]
    fn project_and_agent_rows_keep_independent_selection_shapes() {
        let project = InteractiveItemStyle::PROJECT_ROW;
        assert_eq!(project.selection_inset, InsetRole::Compact);
        assert_eq!(project.content_inset, InsetRole::Standard);
        assert_eq!(project.indicator, SelectionIndicatorRole::None);
        assert_eq!(project.corners.radius, RadiusRole::Overlay);
        let agent = InteractiveItemStyle::AGENT_SESSION_ROW;
        assert_eq!(agent.selection_inset, InsetRole::Flush);
        assert_eq!(agent.indicator, SelectionIndicatorRole::LeadingAccent);
        assert_eq!(agent.corners.radius, RadiusRole::Structural);
    }

    #[test]
    fn tabs_use_flush_structural_surfaces_with_embedded_actions() {
        for level in [TabLevel::Workspace, TabLevel::Content] {
            let contract = InteractiveItemStyle::for_tab(level);
            assert_eq!(contract.selection_inset, InsetRole::Flush);
            assert_eq!(contract.content_inset, InsetRole::Standard);
            assert_eq!(contract.corners.radius, RadiusRole::Overlay);
            assert_eq!(contract.indicator, SelectionIndicatorRole::None);
            assert_eq!(contract.idle_tone, Some(SurfaceTone::TabInactive));
        }
        assert_ne!(
            EmbeddedActionRole::TabTrailing,
            EmbeddedActionRole::ItemTrailing
        );
        assert_ne!(
            EmbeddedActionRole::ItemDestructive,
            EmbeddedActionRole::ItemTrailing
        );
    }

    #[test]
    fn structural_row_roles_own_consistent_heights() {
        assert_eq!(StructuralRowRole::WindowTitlebar.height(), Metrics::HEADER);
        assert_eq!(
            StructuralRowRole::ProjectRailHeader.height(),
            metrics::resolved().workspace_header_height()
        );
        assert_eq!(StructuralRowRole::PaneTabBar.height(), Metrics::HEADER);
        assert_eq!(StructuralRowRole::ContentTabBar.height(), Metrics::HEADER);
        assert_eq!(
            StructuralRowRole::DocumentBar.height(),
            metrics::resolved().workspace_header_height()
        );
        assert_eq!(StructuralRowRole::StatusBar.height(), Metrics::STATUS);
        assert_eq!(
            StructuralRowRole::DenseRow.height(),
            metrics::resolved().dense_row
        );
    }

    #[test]
    fn structural_rows_do_not_own_separator_edges() {
        assert_eq!(
            StructuralRowRole::WindowTitlebar.alignment(),
            ContentAlignment::CenterLeading
        );
        for row in [
            StructuralRowRole::PaneTabBar,
            StructuralRowRole::ContentTabBar,
        ] {
            assert_eq!(row.tone(), SurfaceTone::TabInactive);
        }
        assert_ne!(
            StructuralSeparatorAxis::Horizontal,
            StructuralSeparatorAxis::Vertical
        );
    }

    #[test]
    fn status_bar_and_footer_share_control_height() {
        assert_eq!(Metrics::STATUS, Metrics::CONTROL);
        assert_eq!(palette::crust(&iced::Theme::Dark).border.width, 0.0);
    }
}
