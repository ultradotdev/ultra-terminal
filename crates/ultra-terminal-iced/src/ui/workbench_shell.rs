use std::ops::Range;

use iced::{Element, Rectangle, Size};

use super::layout::{
    InspectorIntent, InspectorUtilityIntent, InspectorUtilityPresentation, InspectorUtilityReveal,
    PanelPresentation, ProjectRailIntent, ProjectRailPresentation, ShellLayout, UtilityLayout,
    WindowMetrics,
};
use super::metrics::Metrics;
use crate::workspace::{SplitAxis, WorkspacePaneId};

pub struct TopEdgePaneHeader<'a, Message> {
    pub pane_id: WorkspacePaneId,
    pub width: f32,
    pub content: Element<'a, Message>,
}

pub struct WorkbenchTopChromeSlots<'a, Message> {
    pub leading_actions: Element<'a, Message>,
    pub pane_headers: Vec<TopEdgePaneHeader<'a, Message>>,
    pub trailing_actions: Element<'a, Message>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellRegionRole {
    TopChrome,
    ProjectNavigation,
    ProjectWorkbench,
    Foreground,
    GlobalOverlay,
    Notifications,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShellRegion {
    pub role: ShellRegionRole,
    pub bounds: Rectangle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkbenchShellRegionPlan {
    pub top_chrome: ShellRegion,
    pub project_navigation: Option<ShellRegion>,
    pub project_workbench: ShellRegion,
    pub foreground: ShellRegion,
    pub global_overlay: ShellRegion,
    pub notifications: ShellRegion,
    pub structural_boundaries: Vec<StructuralBoundary>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShellPolicy {
    pub project_rail_intent: ProjectRailIntent,
    pub inspector_intent: InspectorIntent,
    pub utility_intent: InspectorUtilityIntent,
    pub preferred_project_rail_width: f32,
    pub preferred_inspector_fraction: f32,
    pub inspector_utility_auto_hide_width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShellPresentationSnapshot {
    pub project_rail: Option<ProjectRailPresentation>,
    pub inspector: PanelPresentation,
    pub utility: InspectorUtilityPresentation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneFramePlan {
    pub bounds: Rectangle,
    pub header: Rectangle,
    pub body: Rectangle,
    pub status: Rectangle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UtilityFramePlan {
    pub layout: UtilityLayout,
    pub bounds: Option<Rectangle>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkbenchFramePlan {
    pub window: Rectangle,
    pub layout: ShellLayout,
    pub regions: WorkbenchShellRegionPlan,
    pub project_rail: Option<Rectangle>,
    pub terminal: PaneFramePlan,
    pub inspector: Option<PaneFramePlan>,
    pub workspace_boundary: Option<StructuralBoundary>,
    pub utility: UtilityFramePlan,
}

impl WorkbenchFramePlan {
    pub fn resolve(
        live_size: Size,
        policy: ShellPolicy,
        presentation: ShellPresentationSnapshot,
        utility_reveal: InspectorUtilityReveal,
        backing_scale: f32,
    ) -> Self {
        let layout = ShellLayout::resolve(
            WindowMetrics {
                width: live_size.width,
                height: live_size.height,
            },
            policy.project_rail_intent,
            policy.inspector_intent,
            policy.preferred_project_rail_width,
            policy.preferred_inspector_fraction,
            presentation.project_rail,
        );
        let workbench_width = layout.terminal_rect.width + layout.inspector_width;
        let utility_layout = ShellLayout::resolve_utility_with_auto_hide_width(
            workbench_width,
            layout.inspector_rect.map(|rect| rect.width),
            policy.preferred_inspector_fraction,
            policy.inspector_utility_auto_hide_width,
            policy.utility_intent,
            utility_reveal,
            Some(presentation.utility),
        );
        let regions = WorkbenchShellRegionPlan::resolve_with_utility_at_scale(
            live_size,
            layout,
            Some(utility_layout),
            backing_scale,
        );
        let header_height = Metrics::HEADER.min(live_size.height);
        let status_height = Metrics::STATUS.min((live_size.height - header_height).max(0.0));
        let body_height = (live_size.height - header_height - status_height).max(0.0);
        let pane = |bounds: Rectangle| PaneFramePlan {
            bounds: Rectangle {
                x: bounds.x,
                y: 0.0,
                width: bounds.width,
                height: live_size.height,
            },
            header: Rectangle {
                x: bounds.x,
                y: 0.0,
                width: bounds.width,
                height: header_height,
            },
            body: Rectangle {
                x: bounds.x,
                y: header_height,
                width: bounds.width,
                height: body_height,
            },
            status: Rectangle {
                x: bounds.x,
                y: header_height + body_height,
                width: bounds.width,
                height: status_height,
            },
        };
        let terminal = pane(layout.terminal_rect);
        let inspector = layout.inspector_rect.map(|bounds| {
            let mut plan = pane(bounds);
            if utility_layout.presentation == InspectorUtilityPresentation::DockedInInspector {
                plan.status.width = utility_layout.primary_width;
            }
            plan
        });
        let workspace_boundary = regions
            .structural_boundaries
            .iter()
            .find(|boundary| boundary.role == StructuralBoundaryRole::WorkspaceSplit)
            .cloned();
        let project_rail = regions.project_navigation.map(|region| region.bounds);
        let utility_bounds = match utility_layout.presentation {
            InspectorUtilityPresentation::DockedInInspector => {
                layout.inspector_rect.map(|rect| Rectangle {
                    x: rect.x + rect.width - utility_layout.width,
                    y: header_height,
                    width: utility_layout.width,
                    height: (live_size.height - header_height).max(0.0),
                })
            }
            InspectorUtilityPresentation::WorkspaceOverlay => Some(Rectangle {
                x: (live_size.width - utility_layout.width).max(0.0),
                y: header_height,
                width: utility_layout.width,
                height: (live_size.height - header_height).max(0.0),
            }),
            InspectorUtilityPresentation::Hidden => None,
        };

        Self {
            window: Rectangle {
                x: 0.0,
                y: 0.0,
                width: live_size.width.max(0.0),
                height: live_size.height.max(0.0),
            },
            layout,
            regions,
            project_rail,
            terminal,
            inspector,
            workspace_boundary,
            utility: UtilityFramePlan {
                layout: utility_layout,
                bounds: utility_bounds,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StructuralBoundaryId(u64);

impl StructuralBoundaryId {
    pub const TOP_PLANE: Self = Self(1);
    pub const TERMINAL_INSPECTOR: Self = Self(2);
    pub const PROJECT_WORKBENCH: Self = Self(3);
    pub const INSPECTOR_UTILITY: Self = Self(4);

    pub const fn workspace(index: u64) -> Self {
        Self(1_000 + index)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructuralBoundaryRole {
    TopPlane,
    WorkspaceSplit,
    ProjectNavigation,
    InspectorUtility,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeBoundaryState {
    Idle,
    Hovered,
    Dragging,
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoundaryInteraction {
    Static,
    Resize {
        hit_thickness: f32,
        state: ResizeBoundaryState,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructuralBoundary {
    pub id: StructuralBoundaryId,
    pub role: StructuralBoundaryRole,
    pub axis: SplitAxis,
    pub position: f32,
    pub extent: Range<f32>,
    pub visual_thickness: f32,
    pub interaction: BoundaryInteraction,
}

impl StructuralBoundary {
    pub fn bounds_at_scale(&self, backing_scale: f32) -> (Rectangle, Rectangle) {
        let extent = (self.extent.end - self.extent.start).max(0.0);
        let visual = match self.axis {
            SplitAxis::Vertical => Rectangle {
                x: snap(self.position - self.visual_thickness / 2.0, backing_scale),
                y: self.extent.start,
                width: self.visual_thickness,
                height: extent,
            },
            SplitAxis::Horizontal => Rectangle {
                x: self.extent.start,
                y: snap(self.position - self.visual_thickness / 2.0, backing_scale),
                width: extent,
                height: self.visual_thickness,
            },
        };
        let hit_thickness = match self.interaction {
            BoundaryInteraction::Static => self.visual_thickness,
            BoundaryInteraction::Resize { hit_thickness, .. } => hit_thickness,
        };
        let hit = match self.axis {
            SplitAxis::Vertical => Rectangle {
                x: visual.x + visual.width / 2.0 - hit_thickness / 2.0,
                y: self.extent.start,
                width: hit_thickness,
                height: extent,
            },
            SplitAxis::Horizontal => Rectangle {
                x: self.extent.start,
                y: visual.y + visual.height / 2.0 - hit_thickness / 2.0,
                width: extent,
                height: hit_thickness,
            },
        };
        (visual, hit)
    }

    pub fn vertical_bounds_at_scale(&self, backing_scale: f32) -> (Rectangle, Rectangle) {
        debug_assert_eq!(self.axis, SplitAxis::Vertical);
        self.bounds_at_scale(backing_scale)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InspectorHeaderRegionPlan {
    pub content_navigation: Option<Rectangle>,
    pub mode_control: Option<Rectangle>,
    pub inspector_control: Rectangle,
    pub utility_control: Rectangle,
}

impl InspectorHeaderRegionPlan {
    pub fn resolve(window_width: f32, inspector_width: Option<f32>, mode_visible: bool) -> Self {
        let window_width = window_width.max(0.0);
        let control_y = (Metrics::HEADER - Metrics::CONTROL) / 2.0;
        let utility_x = (window_width - Metrics::SPACE_2 - Metrics::CONTROL).max(0.0);
        let utility_control = Rectangle {
            x: utility_x,
            y: control_y,
            width: Metrics::CONTROL,
            height: Metrics::CONTROL,
        };
        let inspector_x = (utility_x - Metrics::CONTROL_INLINE_GAP - Metrics::CONTROL).max(0.0);
        let inspector_control = Rectangle {
            x: inspector_x,
            y: control_y,
            width: Metrics::CONTROL,
            height: Metrics::CONTROL,
        };
        let mode_x =
            (inspector_x - Metrics::CONTROL_INLINE_GAP - Metrics::INSPECTOR_MODE_WIDTH).max(0.0);
        let content_trailing_x = if mode_visible { mode_x } else { inspector_x };
        let content_navigation = inspector_width.map(|inspector_width| {
            let pane_x = window_width - inspector_width.clamp(0.0, window_width);
            let content_x = (pane_x + Metrics::TAB_STRIP_LEADING_INSET).min(content_trailing_x);
            let content_width =
                (content_trailing_x - Metrics::CONTROL_INLINE_GAP - content_x).max(0.0);
            Rectangle {
                x: content_x,
                y: 0.0,
                width: content_width,
                height: Metrics::HEADER,
            }
        });

        Self {
            content_navigation,
            mode_control: mode_visible.then_some(Rectangle {
                x: mode_x,
                y: control_y,
                width: Metrics::INSPECTOR_MODE_WIDTH,
                height: Metrics::CONTROL,
            }),
            inspector_control,
            utility_control,
        }
    }
}

impl WorkbenchShellRegionPlan {
    pub fn resolve(window: Size, layout: ShellLayout) -> Self {
        Self::resolve_with_utility_at_scale(window, layout, None, 1.0)
    }

    pub fn resolve_at_scale(window: Size, layout: ShellLayout, backing_scale: f32) -> Self {
        Self::resolve_with_utility_at_scale(window, layout, None, backing_scale)
    }

    pub fn resolve_with_utility_at_scale(
        window: Size,
        layout: ShellLayout,
        utility: Option<UtilityLayout>,
        backing_scale: f32,
    ) -> Self {
        let width = window.width.max(0.0);
        let height = window.height.max(0.0);
        let backing_scale = backing_scale.max(1.0);
        let window_bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let top_height = Metrics::HEADER.min(height);
        let body_height = (height - top_height).max(0.0);
        let project_navigation_width = match layout.project_rail {
            ProjectRailPresentation::Docked | ProjectRailPresentation::Collapsed => {
                layout.project_rail_width.clamp(0.0, width)
            }
            ProjectRailPresentation::Hidden => 0.0,
        };
        let project_navigation = (project_navigation_width > 0.0).then_some(ShellRegion {
            role: ShellRegionRole::ProjectNavigation,
            bounds: Rectangle {
                x: 0.0,
                y: top_height,
                width: project_navigation_width,
                height: body_height,
            },
        });

        let mut structural_boundaries = Vec::new();
        structural_boundaries.push(StructuralBoundary {
            id: StructuralBoundaryId::TOP_PLANE,
            role: StructuralBoundaryRole::TopPlane,
            axis: SplitAxis::Horizontal,
            position: snap(top_height, backing_scale),
            extent: 0.0..width,
            visual_thickness: Metrics::RESIZE_BOUNDARY_VISUAL,
            interaction: BoundaryInteraction::Static,
        });
        if project_navigation_width > 0.0 {
            structural_boundaries.push(StructuralBoundary {
                id: StructuralBoundaryId::PROJECT_WORKBENCH,
                role: StructuralBoundaryRole::ProjectNavigation,
                axis: SplitAxis::Vertical,
                position: snap(project_navigation_width, backing_scale),
                extent: top_height..height,
                visual_thickness: Metrics::RESIZE_BOUNDARY_VISUAL,
                interaction: BoundaryInteraction::Static,
            });
        }
        if let Some(inspector) = layout.inspector_rect {
            structural_boundaries.push(StructuralBoundary {
                id: StructuralBoundaryId::TERMINAL_INSPECTOR,
                role: StructuralBoundaryRole::WorkspaceSplit,
                axis: SplitAxis::Vertical,
                position: snap(inspector.x, backing_scale),
                extent: 0.0..height,
                visual_thickness: Metrics::RESIZE_BOUNDARY_VISUAL,
                interaction: BoundaryInteraction::Resize {
                    hit_thickness: Metrics::RESIZE_BOUNDARY_HIT,
                    state: ResizeBoundaryState::Idle,
                },
            });
            if let Some(utility) = utility.filter(|utility| {
                utility.presentation == InspectorUtilityPresentation::DockedInInspector
            }) {
                structural_boundaries.push(StructuralBoundary {
                    id: StructuralBoundaryId::INSPECTOR_UTILITY,
                    role: StructuralBoundaryRole::InspectorUtility,
                    axis: SplitAxis::Vertical,
                    position: snap(inspector.x + inspector.width - utility.width, backing_scale),
                    extent: top_height..height,
                    visual_thickness: Metrics::RESIZE_BOUNDARY_VISUAL,
                    interaction: BoundaryInteraction::Static,
                });
            }
        }

        Self {
            top_chrome: ShellRegion {
                role: ShellRegionRole::TopChrome,
                bounds: Rectangle {
                    x: 0.0,
                    y: 0.0,
                    width,
                    height: top_height,
                },
            },
            project_navigation,
            project_workbench: ShellRegion {
                role: ShellRegionRole::ProjectWorkbench,
                bounds: Rectangle {
                    x: project_navigation_width,
                    y: top_height,
                    width: (width - project_navigation_width).max(0.0),
                    height: body_height,
                },
            },
            foreground: ShellRegion {
                role: ShellRegionRole::Foreground,
                bounds: window_bounds,
            },
            global_overlay: ShellRegion {
                role: ShellRegionRole::GlobalOverlay,
                bounds: window_bounds,
            },
            notifications: ShellRegion {
                role: ShellRegionRole::Notifications,
                bounds: window_bounds,
            },
            structural_boundaries,
        }
    }
}

fn snap(value: f32, backing_scale: f32) -> f32 {
    (value * backing_scale).round() / backing_scale
}

pub struct ProjectNavigationSlots<'a, Message> {
    pub docked: Element<'a, Message>,
    pub collapsed: Element<'a, Message>,
}

pub struct ProjectWorkbenchSlots<'a, Message> {
    pub content: Element<'a, Message>,
}

pub struct WorkbenchBaseSlots<'a, Message> {
    pub top_chrome: Element<'a, Message>,
    pub project_navigation: ProjectNavigationSlots<'a, Message>,
    pub project_workbench: ProjectWorkbenchSlots<'a, Message>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForegroundOverlayPolicy {
    RetainGlobalOverlays,
    RetainModalAndNotifications,
    SuppressGlobalOverlays,
}

pub struct ForegroundSlot<'a, Message> {
    pub content: Element<'a, Message>,
    pub overlay_policy: ForegroundOverlayPolicy,
}

pub struct GlobalOverlaySlots<'a, Message> {
    pub project_navigation: Option<Element<'a, Message>>,
    pub resize_boundary: Option<Element<'a, Message>>,
    pub inspector_utility: Option<Element<'a, Message>>,
    pub anchored: Option<Element<'a, Message>>,
    pub modal: Option<Element<'a, Message>>,
    pub interaction: Option<Element<'a, Message>>,
    pub notifications: Option<Element<'a, Message>>,
}

impl<'a, Message> GlobalOverlaySlots<'a, Message> {
    pub fn into_z_order(self) -> [Option<Element<'a, Message>>; 7] {
        [
            self.resize_boundary,
            self.project_navigation,
            self.inspector_utility,
            self.anchored,
            self.modal,
            self.interaction,
            self.notifications,
        ]
    }

    pub fn into_foreground_z_order(self) -> [Option<Element<'a, Message>>; 2] {
        [self.modal, self.notifications]
    }
}

pub struct WorkbenchShellSlots<'a, Message> {
    pub base: WorkbenchBaseSlots<'a, Message>,
    pub foreground: Option<ForegroundSlot<'a, Message>>,
    pub overlays: GlobalOverlaySlots<'a, Message>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::layout::{InspectorIntent, ProjectRailIntent, ShellLayout, WindowMetrics};

    fn shell_layout(width: f32, rail_intent: ProjectRailIntent) -> ShellLayout {
        ShellLayout::resolve(
            WindowMetrics {
                width,
                height: 900.0,
            },
            rail_intent,
            InspectorIntent::Closed,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        )
    }

    fn shell_layout_with_inspector(width: f32, rail_intent: ProjectRailIntent) -> ShellLayout {
        ShellLayout::resolve(
            WindowMetrics {
                width,
                height: 900.0,
            },
            rail_intent,
            InspectorIntent::Open,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        )
    }

    #[test]
    fn region_plan_has_exactly_one_top_chrome_plane() {
        let layout = shell_layout(1440.0, ProjectRailIntent::Pinned);
        let plan = WorkbenchShellRegionPlan::resolve(Size::new(1440.0, 900.0), layout);

        assert_eq!(plan.top_chrome.role, ShellRegionRole::TopChrome);
        assert_eq!(plan.top_chrome.bounds.y, 0.0);
        assert_eq!(plan.top_chrome.bounds.height, Metrics::HEADER);
        assert_eq!(plan.top_chrome.bounds.width, 1440.0);
        assert_eq!(plan.project_workbench.bounds.y, Metrics::HEADER);
    }

    #[test]
    fn navigation_and_workbench_partition_the_shell_body() {
        for width in [1200.0, 1359.0, 1440.0, 1728.0, 2560.0] {
            let layout = shell_layout(width, ProjectRailIntent::Pinned);
            let plan = WorkbenchShellRegionPlan::resolve(Size::new(width, 900.0), layout);
            let navigation_width = plan
                .project_navigation
                .map_or(0.0, |region| region.bounds.width);

            assert_eq!(plan.project_workbench.bounds.x, navigation_width);
            assert_eq!(
                navigation_width + plan.project_workbench.bounds.width,
                width
            );
            assert_eq!(
                plan.project_workbench.bounds.height,
                900.0 - Metrics::HEADER
            );
        }
    }

    #[test]
    fn hidden_navigation_does_not_reserve_structural_space() {
        let layout = shell_layout(1440.0, ProjectRailIntent::Unpinned);
        let plan = WorkbenchShellRegionPlan::resolve(Size::new(1440.0, 900.0), layout);

        assert!(plan.project_navigation.is_none());
        assert_eq!(plan.project_workbench.bounds.x, 0.0);
        assert_eq!(plan.project_workbench.bounds.width, 1440.0);
    }

    #[test]
    fn foreground_overlays_and_notifications_never_change_base_regions() {
        let layout = shell_layout(1728.0, ProjectRailIntent::Pinned);
        let plan = WorkbenchShellRegionPlan::resolve(Size::new(1728.0, 1117.0), layout);
        let full_window = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 1728.0,
            height: 1117.0,
        };

        assert_eq!(plan.foreground.bounds, full_window);
        assert_eq!(plan.global_overlay.bounds, full_window);
        assert_eq!(plan.notifications.bounds, full_window);
        assert_eq!(plan.top_chrome.bounds.height, Metrics::HEADER);
        assert_eq!(
            plan.project_workbench.bounds.y,
            plan.top_chrome.bounds.height
        );
    }

    #[test]
    fn workspace_boundary_uses_the_inspector_edge_for_the_complete_window_height() {
        let layout = shell_layout_with_inspector(1728.0, ProjectRailIntent::Pinned);
        let inspector = layout.inspector_rect.unwrap();
        let plan =
            WorkbenchShellRegionPlan::resolve_at_scale(Size::new(1728.0, 1117.0), layout, 2.0);
        let boundary = plan
            .structural_boundaries
            .iter()
            .find(|boundary| boundary.role == StructuralBoundaryRole::WorkspaceSplit)
            .unwrap();

        assert_eq!(boundary.role, StructuralBoundaryRole::WorkspaceSplit);
        assert_eq!(boundary.axis, SplitAxis::Vertical);
        assert_eq!(boundary.position, inspector.x);
        assert_eq!(boundary.extent, 0.0..1117.0);
        assert_eq!(boundary.visual_thickness, Metrics::RESIZE_BOUNDARY_VISUAL);
        assert!(matches!(
            boundary.interaction,
            BoundaryInteraction::Resize {
                hit_thickness: Metrics::RESIZE_BOUNDARY_HIT,
                ..
            }
        ));
    }

    #[test]
    fn workspace_boundary_visual_and_hit_geometry_are_independent_and_snapped() {
        let mut layout = shell_layout_with_inspector(1728.0, ProjectRailIntent::Pinned);
        layout.inspector_rect.as_mut().unwrap().x = 900.25;
        let plan =
            WorkbenchShellRegionPlan::resolve_at_scale(Size::new(1728.0, 900.0), layout, 2.0);
        let boundary = plan
            .structural_boundaries
            .iter()
            .find(|boundary| boundary.role == StructuralBoundaryRole::WorkspaceSplit)
            .unwrap();
        let (visual, hit) = boundary.vertical_bounds_at_scale(2.0);

        assert_eq!(boundary.position, 900.5);
        assert_eq!(visual.width, 1.0);
        assert_eq!(hit.width, 10.0);
        assert_eq!((visual.x * 2.0).fract(), 0.0);
        assert_eq!((hit.x * 2.0).fract(), 0.0);
        assert_eq!(visual.height, 900.0);
        assert_eq!(hit.height, 900.0);
    }

    #[test]
    fn closed_inspector_has_no_workspace_boundary() {
        let layout = shell_layout(1728.0, ProjectRailIntent::Pinned);
        let plan = WorkbenchShellRegionPlan::resolve(Size::new(1728.0, 900.0), layout);

        assert!(
            plan.structural_boundaries
                .iter()
                .all(|boundary| boundary.role != StructuralBoundaryRole::WorkspaceSplit)
        );
    }

    #[test]
    fn project_and_docked_utility_boundaries_have_parent_owned_extents() {
        let layout = shell_layout_with_inspector(1728.0, ProjectRailIntent::Pinned);
        let utility = UtilityLayout {
            presentation: InspectorUtilityPresentation::DockedInInspector,
            width: 280.0,
            primary_width: layout.inspector_width - 280.0,
            available: true,
            dock_available: true,
            overlay_available: true,
        };
        let plan = WorkbenchShellRegionPlan::resolve_with_utility_at_scale(
            Size::new(1728.0, 900.0),
            layout,
            Some(utility),
            2.0,
        );
        let project = plan
            .structural_boundaries
            .iter()
            .find(|boundary| boundary.role == StructuralBoundaryRole::ProjectNavigation)
            .unwrap();
        assert_eq!(project.extent, Metrics::HEADER..900.0);
        assert_eq!(project.interaction, BoundaryInteraction::Static);

        let utility = plan
            .structural_boundaries
            .iter()
            .find(|boundary| boundary.role == StructuralBoundaryRole::InspectorUtility)
            .unwrap();
        assert_eq!(utility.extent, Metrics::HEADER..900.0);
        assert_eq!(utility.interaction, BoundaryInteraction::Static);
    }

    #[test]
    fn top_plane_boundary_is_one_continuous_parent_owned_edge() {
        let layout = shell_layout_with_inspector(1728.0, ProjectRailIntent::Pinned);
        let plan =
            WorkbenchShellRegionPlan::resolve_at_scale(Size::new(1728.0, 900.0), layout, 2.0);
        let boundaries = plan
            .structural_boundaries
            .iter()
            .filter(|boundary| boundary.role == StructuralBoundaryRole::TopPlane)
            .collect::<Vec<_>>();
        assert_eq!(boundaries.len(), 1);
        let boundary = boundaries[0];
        assert_eq!(boundary.axis, SplitAxis::Horizontal);
        assert_eq!(boundary.extent, 0.0..1728.0);
        assert_eq!(boundary.position, Metrics::HEADER);
        let (visual, hit) = boundary.bounds_at_scale(2.0);
        assert_eq!(visual, hit);
        assert_eq!(visual.height, Metrics::HAIRLINE);
    }

    #[test]
    fn inspector_visibility_controls_keep_the_same_rectangles_when_mode_is_hidden() {
        for width in [1200.0, 1728.0, 2560.0] {
            let closed = InspectorHeaderRegionPlan::resolve(width, None, false);
            let standalone_utility = InspectorHeaderRegionPlan::resolve(width, None, true);
            let open = InspectorHeaderRegionPlan::resolve(width, Some(width * 0.5), true);

            assert_eq!(closed.mode_control, None);
            assert!(standalone_utility.mode_control.is_some());
            assert!(open.mode_control.is_some());
            assert_eq!(closed.inspector_control, open.inspector_control);
            assert_eq!(closed.utility_control, open.utility_control);
            assert_eq!(standalone_utility.inspector_control, open.inspector_control);
            assert_eq!(standalone_utility.utility_control, open.utility_control);
            assert_eq!(
                open.utility_control.x + open.utility_control.width,
                width - Metrics::SPACE_2
            );
        }
    }

    #[test]
    fn inspector_actions_are_ordered_after_content_navigation() {
        for width in [1200.0, 1728.0, 2560.0] {
            let plan = InspectorHeaderRegionPlan::resolve(width, Some(width * 0.5), true);
            let content = plan.content_navigation.unwrap();
            let mode = plan.mode_control.unwrap();
            let inspector = plan.inspector_control;
            let utility = plan.utility_control;

            assert_eq!(content.height, Metrics::HEADER);
            assert!(content.x + content.width <= mode.x);
            assert_eq!(
                mode.x + mode.width + Metrics::CONTROL_INLINE_GAP,
                inspector.x
            );
            assert_eq!(
                inspector.x + inspector.width + Metrics::CONTROL_INLINE_GAP,
                utility.x
            );
        }
    }

    #[test]
    fn inspector_content_navigation_retains_space_at_supported_widths() {
        for (width, inspector_width) in [(1200.0, 560.0), (1728.0, 680.0), (2560.0, 960.0)] {
            let plan = InspectorHeaderRegionPlan::resolve(width, Some(inspector_width), true);
            assert!(
                plan.content_navigation.unwrap().width > Metrics::CONTENT_TAB_WIDTH,
                "{width}px window must retain at least one complete content tab"
            );
        }
    }

    fn live_policy() -> ShellPolicy {
        ShellPolicy {
            project_rail_intent: ProjectRailIntent::Pinned,
            inspector_intent: InspectorIntent::Open,
            utility_intent: InspectorUtilityIntent::FollowInspector,
            preferred_project_rail_width: Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            preferred_inspector_fraction: 0.5,
            inspector_utility_auto_hide_width: Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_DEFAULT,
        }
    }

    #[test]
    fn frame_plan_tracks_dense_live_sizes_while_reported_geometry_is_stale() {
        let stale_layout = ShellLayout::resolve(
            WindowMetrics {
                width: 1728.0,
                height: 900.0,
            },
            ProjectRailIntent::Pinned,
            InspectorIntent::Open,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        );
        let presentation = ShellPresentationSnapshot {
            project_rail: Some(stale_layout.project_rail),
            inspector: stale_layout.inspector,
            utility: InspectorUtilityPresentation::DockedInInspector,
        };

        for width in (1200..=3440).chain((1200..=3440).rev()).step_by(7) {
            let width = width as f32;
            let frame = WorkbenchFramePlan::resolve(
                Size::new(width, 900.0),
                live_policy(),
                presentation,
                InspectorUtilityReveal::Closed,
                2.0,
            );
            let rail_width = frame.project_rail.map_or(0.0, |rail| rail.width);
            let inspector_width = frame.inspector.map_or(0.0, |pane| pane.bounds.width);

            assert_eq!(
                rail_width + frame.terminal.bounds.width + inspector_width,
                width
            );
            assert_eq!(frame.terminal.header.x, frame.terminal.body.x);
            assert_eq!(frame.terminal.body.x, frame.terminal.status.x);
            if let Some(inspector) = frame.inspector {
                assert_eq!(inspector.header.x, inspector.body.x);
                assert_eq!(inspector.body.x, inspector.status.x);
                assert_eq!(
                    frame.workspace_boundary.as_ref().unwrap().position,
                    inspector.bounds.x
                );
            }
            assert_eq!(frame.window.width, width);
        }
    }

    #[test]
    fn frame_plan_keeps_boundary_visual_and_hit_corridor_on_one_live_coordinate() {
        for scale in [1.0, 2.0] {
            for width in [1200.0, 1359.0, 1360.0, 1728.0, 2560.0, 3440.0] {
                let frame = WorkbenchFramePlan::resolve(
                    Size::new(width, 900.0),
                    live_policy(),
                    ShellPresentationSnapshot {
                        project_rail: None,
                        inspector: PanelPresentation::Hidden,
                        utility: InspectorUtilityPresentation::Hidden,
                    },
                    InspectorUtilityReveal::Closed,
                    scale,
                );
                let boundary = frame.workspace_boundary.unwrap();
                let (visual, hit) = boundary.vertical_bounds_at_scale(scale);

                assert_eq!(visual.width, Metrics::RESIZE_BOUNDARY_VISUAL);
                assert_eq!(hit.width, Metrics::RESIZE_BOUNDARY_HIT);
                assert_eq!(visual.x + visual.width / 2.0, hit.x + hit.width / 2.0);
                assert_eq!(boundary.extent, 0.0..900.0);
            }
        }
    }

    #[test]
    fn frame_plan_hides_persisted_utility_when_inspector_closes() {
        for width in [2560.0, 3440.0] {
            let size = Size::new(width, 900.0);
            let open = WorkbenchFramePlan::resolve(
                size,
                live_policy(),
                ShellPresentationSnapshot {
                    project_rail: None,
                    inspector: PanelPresentation::Docked,
                    utility: InspectorUtilityPresentation::DockedInInspector,
                },
                InspectorUtilityReveal::Closed,
                2.0,
            );
            let closed = WorkbenchFramePlan::resolve(
                size,
                ShellPolicy {
                    inspector_intent: InspectorIntent::Closed,
                    utility_intent: InspectorUtilityIntent::Visible,
                    ..live_policy()
                },
                ShellPresentationSnapshot {
                    project_rail: None,
                    inspector: PanelPresentation::Hidden,
                    utility: InspectorUtilityPresentation::Hidden,
                },
                InspectorUtilityReveal::Closed,
                2.0,
            );

            assert_eq!(
                open.utility.layout.presentation,
                InspectorUtilityPresentation::DockedInInspector
            );
            assert_eq!(
                closed.utility.layout.presentation,
                InspectorUtilityPresentation::Hidden
            );
            assert!(closed.utility.bounds.is_none());
        }
    }
}
