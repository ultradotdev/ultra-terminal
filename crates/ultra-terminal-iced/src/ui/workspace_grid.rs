use std::collections::HashSet;

use iced::widget::{column, container, mouse_area, row};
use iced::{Element, Length, Padding, Point, Rectangle};

use super::layout::InspectorUtilityPresentation;
use super::metrics::Metrics;
use super::pane_frame::{PaneFrame, PaneFrameContent};
use super::workbench_shell::{
    BoundaryInteraction, PaneFramePlan, StructuralBoundary, StructuralBoundaryId,
    StructuralBoundaryRole, WorkbenchFramePlan,
};
use crate::workspace::{
    SplitAxis, WorkspaceLayoutNode, WorkspacePaneId, WorkspaceSplitAddress, WorkspaceSplitBranch,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneHeaderPlacement {
    NativeTopEdge,
    Interior,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EdgeMask {
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneMinimum {
    pub width: f32,
    pub height: f32,
}

impl PaneMinimum {
    pub const TERMINAL: Self = Self {
        width: 520.0,
        height: 240.0,
    };
    pub const INSPECTOR: Self = Self {
        width: 560.0,
        height: 240.0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneRegion {
    pub pane_id: WorkspacePaneId,
    pub bounds: Rectangle,
    pub frame: PaneFramePlan,
    pub header_placement: PaneHeaderPlacement,
    pub edge_ownership: EdgeMask,
    pub body_padding: Padding,
}

impl EdgeMask {
    // Keep the logical cells contiguous for hit testing, adjacency and dragging.
    // Neighbours each contribute half the gap from their body, never the outer rim.
    fn split_padding(self, width: f32, height: f32) -> Padding {
        let x = Metrics::SPLIT_GAP.min(width) / 2.0;
        let y = Metrics::SPLIT_GAP.min(height) / 2.0;
        Padding {
            left: if self.left { 0.0 } else { x },
            right: if self.right { 0.0 } else { x },
            top: if self.top { 0.0 } else { y },
            bottom: if self.bottom { 0.0 } else { y },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceRegionPlan {
    pub panes: Vec<PaneRegion>,
    pub structural_boundaries: Vec<StructuralBoundary>,
    pub splits: Vec<WorkspaceSplitRegion>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSplitRegion {
    pub address: WorkspaceSplitAddress,
    pub boundary_id: StructuralBoundaryId,
    pub axis: SplitAxis,
    pub parent_bounds: Rectangle,
    pub resolved_ratio: f32,
    pub pane_ids: Vec<WorkspacePaneId>,
}

impl WorkspaceRegionPlan {
    pub fn resolve_for_frame(
        layout: &WorkspaceLayoutNode,
        frame: &WorkbenchFramePlan,
        backing_scale: f32,
        minimum: impl Fn(WorkspacePaneId) -> PaneMinimum,
    ) -> Self {
        let bounds = frame.regions.project_workbench.bounds;
        let mut plan = Self::resolve(layout, bounds, backing_scale, minimum);
        // Only exposed window edges need a gutter. Keep the full cells for
        // tab bars, status bars, split dragging and neighbour detection.
        plan.inset_window_edges(
            frame.project_rail.is_none(),
            frame.utility.layout.presentation != InspectorUtilityPresentation::DockedInInspector,
        );
        plan
    }

    fn inset_window_edges(&mut self, left: bool, right: bool) {
        for pane in &mut self.panes {
            let body = &mut pane.frame.body;
            let inset = Metrics::CONTENT_PADDING.min(body.width / 2.0);
            if left && pane.edge_ownership.left {
                pane.body_padding.left += inset;
                body.x += inset;
                body.width -= inset;
            }
            if right && pane.edge_ownership.right {
                pane.body_padding.right += inset;
                body.width -= inset;
            }
        }
    }

    pub fn resolve(
        layout: &WorkspaceLayoutNode,
        bounds: Rectangle,
        backing_scale: f32,
        minimum: impl Fn(WorkspacePaneId) -> PaneMinimum,
    ) -> Self {
        let mut plan = Self {
            panes: Vec::new(),
            structural_boundaries: Vec::new(),
            splits: Vec::new(),
        };
        let mut next_boundary_id = 0;
        let mut address = Vec::new();
        resolve_node(
            layout,
            bounds,
            bounds,
            backing_scale.max(1.0),
            &minimum,
            &mut next_boundary_id,
            &mut address,
            &mut plan,
        );
        plan.panes.sort_by(|a, b| {
            a.bounds
                .y
                .total_cmp(&b.bounds.y)
                .then(a.bounds.x.total_cmp(&b.bounds.x))
        });
        plan
    }

    pub fn pane(&self, pane_id: WorkspacePaneId) -> Option<&PaneRegion> {
        self.panes.iter().find(|pane| pane.pane_id == pane_id)
    }

    pub fn top_edge_panes(&self) -> impl Iterator<Item = &PaneRegion> {
        self.panes
            .iter()
            .filter(|pane| pane.header_placement == PaneHeaderPlacement::NativeTopEdge)
    }

    pub fn nearest_adjacent_pane(
        &self,
        source: WorkspacePaneId,
        eligible: impl Fn(WorkspacePaneId) -> bool,
    ) -> Option<WorkspacePaneId> {
        let source = self.pane(source)?;
        let mut candidates = self
            .panes
            .iter()
            .enumerate()
            .filter(|(_, candidate)| candidate.pane_id != source.pane_id)
            .filter(|(_, candidate)| eligible(candidate.pane_id))
            .filter_map(|(order, candidate)| {
                let shared = shared_edge_length(source.bounds, candidate.bounds);
                (shared > 0.5).then(|| {
                    let source_center =
                        Point::new(source.bounds.center_x(), source.bounds.center_y());
                    let candidate_center =
                        Point::new(candidate.bounds.center_x(), candidate.bounds.center_y());
                    let dx = source_center.x - candidate_center.x;
                    let dy = source_center.y - candidate_center.y;
                    (candidate.pane_id, shared, dx * dx + dy * dy, order)
                })
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then(a.2.total_cmp(&b.2))
                .then(a.3.cmp(&b.3))
        });
        candidates.first().map(|candidate| candidate.0)
    }
}

fn shared_edge_length(first: Rectangle, second: Rectangle) -> f32 {
    let vertical = if approximately_equal(first.x + first.width, second.x)
        || approximately_equal(second.x + second.width, first.x)
    {
        overlap_length(
            first.y,
            first.y + first.height,
            second.y,
            second.y + second.height,
        )
    } else {
        0.0
    };
    let horizontal = if approximately_equal(first.y + first.height, second.y)
        || approximately_equal(second.y + second.height, first.y)
    {
        overlap_length(
            first.x,
            first.x + first.width,
            second.x,
            second.x + second.width,
        )
    } else {
        0.0
    };
    vertical.max(horizontal)
}

fn overlap_length(first_start: f32, first_end: f32, second_start: f32, second_end: f32) -> f32 {
    first_end.min(second_end) - first_start.max(second_start)
}

fn resolve_node(
    node: &WorkspaceLayoutNode,
    bounds: Rectangle,
    workspace_bounds: Rectangle,
    backing_scale: f32,
    minimum: &impl Fn(WorkspacePaneId) -> PaneMinimum,
    next_boundary_id: &mut u64,
    address: &mut Vec<WorkspaceSplitBranch>,
    plan: &mut WorkspaceRegionPlan,
) {
    match node {
        WorkspaceLayoutNode::Leaf(pane_id) => {
            let top_edge = approximately_equal(bounds.y, workspace_bounds.y);
            let header_placement = if top_edge {
                PaneHeaderPlacement::NativeTopEdge
            } else {
                PaneHeaderPlacement::Interior
            };
            let local_header_height = if top_edge { 0.0 } else { Metrics::HEADER };
            let status_height = Metrics::STATUS.min((bounds.height - local_header_height).max(0.0));
            let body_height = (bounds.height - local_header_height - status_height).max(0.0);
            let header = if top_edge {
                Rectangle {
                    x: bounds.x,
                    y: (workspace_bounds.y - Metrics::HEADER).max(0.0),
                    width: bounds.width,
                    height: Metrics::HEADER.min(workspace_bounds.y),
                }
            } else {
                Rectangle {
                    x: bounds.x,
                    y: bounds.y,
                    width: bounds.width,
                    height: local_header_height.min(bounds.height),
                }
            };
            let edge_ownership = EdgeMask {
                top: top_edge,
                right: approximately_equal(
                    bounds.x + bounds.width,
                    workspace_bounds.x + workspace_bounds.width,
                ),
                bottom: approximately_equal(
                    bounds.y + bounds.height,
                    workspace_bounds.y + workspace_bounds.height,
                ),
                left: approximately_equal(bounds.x, workspace_bounds.x),
            };
            let pad = edge_ownership.split_padding(bounds.width, body_height);
            plan.panes.push(PaneRegion {
                pane_id: *pane_id,
                bounds,
                frame: PaneFramePlan {
                    bounds,
                    header,
                    body: Rectangle {
                        x: bounds.x + pad.left,
                        y: bounds.y + local_header_height + pad.top,
                        width: (bounds.width - pad.x()).max(0.0),
                        height: (body_height - pad.y()).max(0.0),
                    },
                    status: Rectangle {
                        x: bounds.x,
                        y: bounds.y + local_header_height + body_height,
                        width: bounds.width,
                        height: status_height,
                    },
                },
                header_placement,
                edge_ownership,
                body_padding: pad,
            });
        }
        WorkspaceLayoutNode::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let first_minimum = subtree_minimum(first, minimum);
            let second_minimum = subtree_minimum(second, minimum);
            let resolved_ratio =
                clamped_ratio(*axis, *ratio, bounds, first_minimum, second_minimum);
            let (first_bounds, second_bounds, position, extent) = match axis {
                SplitAxis::Vertical => {
                    let first_width =
                        snap(bounds.width * resolved_ratio, backing_scale).clamp(0.0, bounds.width);
                    let position = bounds.x + first_width;
                    (
                        Rectangle {
                            width: first_width,
                            ..bounds
                        },
                        Rectangle {
                            x: position,
                            width: (bounds.width - first_width).max(0.0),
                            ..bounds
                        },
                        position,
                        if approximately_equal(bounds.y, workspace_bounds.y) {
                            (workspace_bounds.y - Metrics::HEADER).max(0.0)
                                ..bounds.y + bounds.height
                        } else {
                            bounds.y..bounds.y + bounds.height
                        },
                    )
                }
                SplitAxis::Horizontal => {
                    let first_height = snap(bounds.height * resolved_ratio, backing_scale)
                        .clamp(0.0, bounds.height);
                    let position = bounds.y + first_height;
                    (
                        Rectangle {
                            height: first_height,
                            ..bounds
                        },
                        Rectangle {
                            y: position,
                            height: (bounds.height - first_height).max(0.0),
                            ..bounds
                        },
                        position,
                        bounds.x..bounds.x + bounds.width,
                    )
                }
            };
            let boundary_id = StructuralBoundaryId::workspace(*next_boundary_id);
            plan.structural_boundaries.push(StructuralBoundary {
                id: boundary_id,
                role: StructuralBoundaryRole::WorkspaceSplit,
                axis: *axis,
                position: snap(position, backing_scale),
                extent,
                visual_thickness: Metrics::RESIZE_BOUNDARY_VISUAL,
                interaction: BoundaryInteraction::Static,
            });
            plan.splits.push(WorkspaceSplitRegion {
                address: WorkspaceSplitAddress(address.clone()),
                boundary_id,
                axis: *axis,
                parent_bounds: bounds,
                resolved_ratio,
                pane_ids: layout_pane_ids(node),
            });
            *next_boundary_id += 1;
            address.push(WorkspaceSplitBranch::First);
            resolve_node(
                first,
                first_bounds,
                workspace_bounds,
                backing_scale,
                minimum,
                next_boundary_id,
                address,
                plan,
            );
            address.pop();
            address.push(WorkspaceSplitBranch::Second);
            resolve_node(
                second,
                second_bounds,
                workspace_bounds,
                backing_scale,
                minimum,
                next_boundary_id,
                address,
                plan,
            );
            address.pop();
        }
    }
}

fn layout_pane_ids(node: &WorkspaceLayoutNode) -> Vec<WorkspacePaneId> {
    match node {
        WorkspaceLayoutNode::Leaf(pane_id) => vec![*pane_id],
        WorkspaceLayoutNode::Split { first, second, .. } => {
            let mut panes = layout_pane_ids(first);
            panes.extend(layout_pane_ids(second));
            panes
        }
    }
}

fn subtree_minimum(
    node: &WorkspaceLayoutNode,
    minimum: &impl Fn(WorkspacePaneId) -> PaneMinimum,
) -> PaneMinimum {
    match node {
        WorkspaceLayoutNode::Leaf(pane_id) => minimum(*pane_id),
        WorkspaceLayoutNode::Split {
            axis,
            first,
            second,
            ..
        } => {
            let first = subtree_minimum(first, minimum);
            let second = subtree_minimum(second, minimum);
            match axis {
                SplitAxis::Vertical => PaneMinimum {
                    width: first.width + second.width,
                    height: first.height.max(second.height),
                },
                SplitAxis::Horizontal => PaneMinimum {
                    width: first.width.max(second.width),
                    height: first.height + second.height,
                },
            }
        }
    }
}

fn clamped_ratio(
    axis: SplitAxis,
    preferred: f32,
    bounds: Rectangle,
    first: PaneMinimum,
    second: PaneMinimum,
) -> f32 {
    let available = match axis {
        SplitAxis::Vertical => bounds.width,
        SplitAxis::Horizontal => bounds.height,
    }
    .max(0.0);
    let first_minimum = match axis {
        SplitAxis::Vertical => first.width,
        SplitAxis::Horizontal => first.height,
    };
    let second_minimum = match axis {
        SplitAxis::Vertical => second.width,
        SplitAxis::Horizontal => second.height,
    };
    if available <= 0.0 {
        return 0.5;
    }
    let combined_minimum = first_minimum + second_minimum;
    let minimum_proportion = || (first_minimum / combined_minimum).clamp(0.05, 0.95);
    if combined_minimum >= available {
        return minimum_proportion();
    }
    let minimum = (first_minimum / available).clamp(0.0, 1.0);
    let maximum = (1.0 - second_minimum / available).clamp(0.0, 1.0);
    if minimum > maximum {
        return minimum_proportion();
    }
    if preferred.is_finite() {
        preferred.clamp(minimum, maximum)
    } else {
        0.5_f32.clamp(minimum, maximum)
    }
}

fn approximately_equal(a: f32, b: f32) -> bool {
    (a - b).abs() <= f32::EPSILON * 8.0
}

fn snap(value: f32, backing_scale: f32) -> f32 {
    (value * backing_scale).round() / backing_scale
}

pub struct WorkspaceGrid {
    layout: WorkspaceLayoutNode,
    top_edge_panes: HashSet<WorkspacePaneId>,
}

impl WorkspaceGrid {
    pub fn new(layout: WorkspaceLayoutNode) -> Self {
        let top_edge_panes = top_edge_panes(&layout);
        Self {
            layout,
            top_edge_panes,
        }
    }

    pub fn layout(&self) -> &WorkspaceLayoutNode {
        &self.layout
    }

    pub fn sync_layout(&mut self, layout: WorkspaceLayoutNode) {
        if self.layout == layout {
            return;
        }
        self.top_edge_panes = top_edge_panes(&layout);
        self.layout = layout;
    }

    pub fn contains(&self, pane_id: WorkspacePaneId) -> bool {
        layout_contains(&self.layout, pane_id)
    }

    pub fn view<'a, Message: Clone + 'a>(
        &'a self,
        plan: &WorkspaceRegionPlan,
        active_pane: WorkspacePaneId,
        content: impl Fn(WorkspacePaneId, PaneHeaderPlacement, bool) -> PaneFrameContent<'a, Message>,
        on_activate: impl Fn(WorkspacePaneId) -> Message + 'a,
    ) -> Element<'a, Message> {
        compose_node(&self.layout, plan, active_pane, &content, &on_activate)
    }
}

fn compose_node<'a, Message: Clone + 'a>(
    node: &WorkspaceLayoutNode,
    plan: &WorkspaceRegionPlan,
    active_pane: WorkspacePaneId,
    content: &impl Fn(WorkspacePaneId, PaneHeaderPlacement, bool) -> PaneFrameContent<'a, Message>,
    on_activate: &impl Fn(WorkspacePaneId) -> Message,
) -> Element<'a, Message> {
    match node {
        WorkspaceLayoutNode::Leaf(pane_id) => {
            let region = plan
                .pane(*pane_id)
                .expect("resolved WorkspaceGrid plan must contain every layout leaf");
            let pane = PaneFrame::view(
                content(*pane_id, region.header_placement, *pane_id == active_pane),
                region.header_placement,
                region.body_padding,
            );
            container(mouse_area(pane).on_press(on_activate(*pane_id)))
                .width(Length::Fixed(region.bounds.width))
                .height(Length::Fixed(region.bounds.height))
                .clip(true)
                .into()
        }
        WorkspaceLayoutNode::Split {
            axis,
            first,
            second,
            ..
        } => {
            let first_bounds = subtree_bounds(first, plan);
            let second_bounds = subtree_bounds(second, plan);
            let first = compose_node(first, plan, active_pane, content, on_activate);
            let second = compose_node(second, plan, active_pane, content, on_activate);
            match axis {
                SplitAxis::Vertical => row![
                    container(first)
                        .width(Length::Fixed(first_bounds.width))
                        .height(Length::Fill)
                        .clip(true),
                    container(second)
                        .width(Length::Fixed(second_bounds.width))
                        .height(Length::Fill)
                        .clip(true),
                ]
                .spacing(0)
                .width(Length::Fixed(first_bounds.width + second_bounds.width))
                .height(Length::Fill)
                .into(),
                SplitAxis::Horizontal => column![
                    container(first)
                        .width(Length::Fill)
                        .height(Length::Fixed(first_bounds.height))
                        .clip(true),
                    container(second)
                        .width(Length::Fill)
                        .height(Length::Fixed(second_bounds.height))
                        .clip(true),
                ]
                .spacing(0)
                .width(Length::Fill)
                .height(Length::Fixed(first_bounds.height + second_bounds.height))
                .into(),
            }
        }
    }
}

fn subtree_bounds(node: &WorkspaceLayoutNode, plan: &WorkspaceRegionPlan) -> Rectangle {
    match node {
        WorkspaceLayoutNode::Leaf(pane_id) => {
            plan.pane(*pane_id)
                .expect("resolved WorkspaceGrid plan must contain every layout leaf")
                .bounds
        }
        WorkspaceLayoutNode::Split { first, second, .. } => {
            let first = subtree_bounds(first, plan);
            let second = subtree_bounds(second, plan);
            let left = first.x.min(second.x);
            let top = first.y.min(second.y);
            let right = (first.x + first.width).max(second.x + second.width);
            let bottom = (first.y + first.height).max(second.y + second.height);
            Rectangle {
                x: left,
                y: top,
                width: (right - left).max(0.0),
                height: (bottom - top).max(0.0),
            }
        }
    }
}

fn layout_contains(layout: &WorkspaceLayoutNode, pane_id: WorkspacePaneId) -> bool {
    match layout {
        WorkspaceLayoutNode::Leaf(candidate) => *candidate == pane_id,
        WorkspaceLayoutNode::Split { first, second, .. } => {
            layout_contains(first, pane_id) || layout_contains(second, pane_id)
        }
    }
}

fn top_edge_panes(layout: &WorkspaceLayoutNode) -> HashSet<WorkspacePaneId> {
    fn visit(node: &WorkspaceLayoutNode, touches_top: bool, panes: &mut HashSet<WorkspacePaneId>) {
        match node {
            WorkspaceLayoutNode::Leaf(pane_id) => {
                if touches_top {
                    panes.insert(*pane_id);
                }
            }
            WorkspaceLayoutNode::Split {
                axis,
                first,
                second,
                ..
            } => {
                visit(first, touches_top, panes);
                visit(second, touches_top && *axis == SplitAxis::Vertical, panes);
            }
        }
    }
    let mut panes = HashSet::new();
    visit(layout, true, &mut panes);
    panes
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERMINAL_A: WorkspacePaneId = WorkspacePaneId(101);
    const TERMINAL_B: WorkspacePaneId = WorkspacePaneId(102);
    const FILES: WorkspacePaneId = WorkspacePaneId(201);
    const GIT: WorkspacePaneId = WorkspacePaneId(202);

    fn minimum(pane_id: WorkspacePaneId) -> PaneMinimum {
        if pane_id == TERMINAL_A || pane_id == TERMINAL_B {
            PaneMinimum::TERMINAL
        } else {
            PaneMinimum::INSPECTOR
        }
    }

    #[test]
    fn exposed_window_edges_inset_only_the_body() {
        let bounds = Rectangle {
            x: 0.0,
            y: Metrics::HEADER,
            width: 1400.0,
            height: 854.0,
        };
        for (left, right) in [(false, true), (true, true), (false, false), (true, false)] {
            let mut plan = WorkspaceRegionPlan::resolve(
                &WorkspaceLayoutNode::Leaf(TERMINAL_A),
                bounds,
                2.0,
                minimum,
            );
            plan.inset_window_edges(left, right);
            let pane = plan.pane(TERMINAL_A).unwrap();
            let start = if left { Metrics::CONTENT_PADDING } else { 0.0 };
            let end = if right { Metrics::CONTENT_PADDING } else { 0.0 };
            assert_eq!(pane.frame.body.x, start);
            assert_eq!(pane.frame.body.width, bounds.width - start - end);
            assert_eq!(pane.body_padding.x(), start + end);
            assert_eq!(pane.frame.header.width, bounds.width);
            assert_eq!(pane.frame.status.width, bounds.width);
        }
    }

    #[test]
    fn two_top_edge_panes_project_headers_and_share_one_boundary() {
        let layout = WorkspaceLayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_A)),
            second: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_B)),
        };
        let plan = WorkspaceRegionPlan::resolve(
            &layout,
            Rectangle {
                x: 0.0,
                y: Metrics::HEADER,
                width: 1400.0,
                height: 854.0,
            },
            2.0,
            minimum,
        );
        assert_eq!(plan.panes.len(), 2);
        assert!(
            plan.panes
                .iter()
                .all(|pane| pane.header_placement == PaneHeaderPlacement::NativeTopEdge)
        );
        assert_eq!(plan.structural_boundaries.len(), 1);
        assert_eq!(plan.structural_boundaries[0].extent, 0.0..900.0);
        let left = plan.pane(TERMINAL_A).unwrap();
        let right = plan.pane(TERMINAL_B).unwrap();
        assert_eq!(left.frame.body.x, left.bounds.x);
        assert_eq!(
            right.frame.body.x - left.frame.body.x - left.frame.body.width,
            Metrics::SPLIT_GAP
        );
        assert_eq!(right.frame.body.x + right.frame.body.width, 1400.0);
        assert_eq!(left.frame.header.width, left.bounds.width);
        assert_eq!(right.frame.header.width, right.bounds.width);
        assert_eq!(
            left.frame.header.x + left.frame.header.width,
            right.frame.header.x
        );
        assert_eq!(left.bounds.width + right.bounds.width, 1400.0);
        let mut inset = plan.clone();
        inset.inset_window_edges(false, true);
        assert_eq!(inset.pane(TERMINAL_A).unwrap(), left);
        let outer = inset.pane(TERMINAL_B).unwrap();
        assert_eq!(outer.frame.body.x, right.frame.body.x);
        assert_eq!(
            outer.frame.body.width,
            right.frame.body.width - Metrics::CONTENT_PADDING
        );
        assert_eq!(inset.structural_boundaries, plan.structural_boundaries);
    }

    #[test]
    fn lower_inspector_owns_a_local_header() {
        let layout = WorkspaceLayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.52,
            first: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_A)),
            second: Box::new(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(FILES)),
                second: Box::new(WorkspaceLayoutNode::Leaf(GIT)),
            }),
        };
        let plan = WorkspaceRegionPlan::resolve(
            &layout,
            Rectangle {
                x: 0.0,
                y: Metrics::HEADER,
                width: 1800.0,
                height: 954.0,
            },
            2.0,
            minimum,
        );
        assert_eq!(
            plan.pane(GIT).unwrap().header_placement,
            PaneHeaderPlacement::Interior
        );
        assert_eq!(
            plan.pane(FILES).unwrap().header_placement,
            PaneHeaderPlacement::NativeTopEdge
        );
        assert_eq!(plan.structural_boundaries.len(), 2);
    }

    #[test]
    fn adjacent_pane_prefers_shared_edge_then_center_distance_then_layout_order() {
        let layout = WorkspaceLayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_A)),
            second: Box::new(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.7,
                first: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_B)),
                second: Box::new(WorkspaceLayoutNode::Leaf(FILES)),
            }),
        };
        let plan = WorkspaceRegionPlan::resolve(
            &layout,
            Rectangle {
                x: 0.0,
                y: Metrics::HEADER,
                width: 1800.0,
                height: 900.0,
            },
            2.0,
            minimum,
        );

        assert_eq!(
            plan.nearest_adjacent_pane(TERMINAL_A, |_| true),
            Some(TERMINAL_B)
        );
        assert_eq!(
            plan.nearest_adjacent_pane(TERMINAL_A, |pane| pane != TERMINAL_B),
            Some(FILES)
        );
    }

    #[test]
    fn minima_clamp_ratios_without_layout_gutters() {
        let layout = WorkspaceLayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.1,
            first: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_A)),
            second: Box::new(WorkspaceLayoutNode::Leaf(FILES)),
        };
        let bounds = Rectangle {
            x: 0.0,
            y: Metrics::HEADER,
            width: 1200.0,
            height: 594.0,
        };
        let plan = WorkspaceRegionPlan::resolve(&layout, bounds, 1.0, minimum);
        let terminal = plan.pane(TERMINAL_A).unwrap();
        let files = plan.pane(FILES).unwrap();
        assert!(terminal.bounds.width >= PaneMinimum::TERMINAL.width);
        assert!(files.bounds.width >= PaneMinimum::INSPECTOR.width);
        assert_eq!(terminal.bounds.x + terminal.bounds.width, files.bounds.x);
        assert_eq!(terminal.bounds.width + files.bounds.width, bounds.width);
    }

    #[test]
    fn impossible_nested_minima_still_produce_monotonic_non_overlapping_columns() {
        let layout = WorkspaceLayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.64,
            first: Box::new(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_A)),
                second: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_B)),
            }),
            second: Box::new(WorkspaceLayoutNode::Leaf(FILES)),
        };
        let bounds = Rectangle {
            x: 52.0,
            y: Metrics::HEADER,
            width: 948.0,
            height: 594.0,
        };
        let plan = WorkspaceRegionPlan::resolve(&layout, bounds, 2.0, minimum);
        let left = plan.pane(TERMINAL_A).unwrap().bounds;
        let middle = plan.pane(TERMINAL_B).unwrap().bounds;
        let inspector = plan.pane(FILES).unwrap().bounds;

        assert_eq!(left.x, bounds.x);
        assert_eq!(left.x + left.width, middle.x);
        assert_eq!(middle.x + middle.width, inspector.x);
        assert_eq!(inspector.x + inspector.width, bounds.x + bounds.width);
        assert!(left.width > 0.0);
        assert!(middle.width > 0.0);
        assert!(inspector.width > 0.0);

        let mut boundaries = plan
            .structural_boundaries
            .iter()
            .filter(|boundary| boundary.axis == SplitAxis::Vertical)
            .map(|boundary| boundary.position)
            .collect::<Vec<_>>();
        boundaries.sort_by(f32::total_cmp);
        assert_eq!(boundaries, vec![middle.x, inspector.x]);
    }

    #[test]
    fn exact_nested_minimum_width_never_inverts_ratio_bounds() {
        let layout = WorkspaceLayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Vertical,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_A)),
                second: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_B)),
            }),
            second: Box::new(WorkspaceLayoutNode::Leaf(WorkspacePaneId(103))),
        };

        for width in [1559.0, 1559.5, 1560.0, 1560.5, 1561.0] {
            let bounds = Rectangle {
                x: 0.0,
                y: Metrics::HEADER,
                width,
                height: 594.0,
            };
            let plan =
                WorkspaceRegionPlan::resolve(&layout, bounds, 2.0, |_| PaneMinimum::TERMINAL);
            let left = plan.pane(TERMINAL_A).unwrap().bounds;
            let middle = plan.pane(TERMINAL_B).unwrap().bounds;
            let right = plan.pane(WorkspacePaneId(103)).unwrap().bounds;

            assert_eq!(left.x + left.width, middle.x);
            assert_eq!(middle.x + middle.width, right.x);
            assert_eq!(right.x + right.width, bounds.x + bounds.width);
            assert!(left.width >= 0.0);
            assert!(middle.width >= 0.0);
            assert!(right.width >= 0.0);
        }
    }

    #[test]
    fn horizontal_split_clamps_to_pane_height_minima() {
        let layout = WorkspaceLayoutNode::Split {
            axis: SplitAxis::Horizontal,
            ratio: 0.05,
            first: Box::new(WorkspaceLayoutNode::Leaf(FILES)),
            second: Box::new(WorkspaceLayoutNode::Leaf(GIT)),
        };
        let plan = WorkspaceRegionPlan::resolve(
            &layout,
            Rectangle {
                x: 0.0,
                y: Metrics::HEADER,
                width: 1200.0,
                height: 640.0,
            },
            1.0,
            minimum,
        );
        assert!(plan.pane(FILES).unwrap().bounds.height >= PaneMinimum::INSPECTOR.height);
        assert!(plan.pane(GIT).unwrap().bounds.height >= PaneMinimum::INSPECTOR.height);
    }

    #[test]
    fn pane_frames_fill_the_workspace_without_header_or_status_overlap() {
        let layout = WorkspaceLayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_A)),
            second: Box::new(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(FILES)),
                second: Box::new(WorkspaceLayoutNode::Leaf(GIT)),
            }),
        };
        let bounds = Rectangle {
            x: 280.0,
            y: Metrics::HEADER,
            width: 1448.0,
            height: 854.0,
        };
        let plan = WorkspaceRegionPlan::resolve(&layout, bounds, 2.0, minimum);
        let terminal = plan.pane(TERMINAL_A).unwrap();
        let files = plan.pane(FILES).unwrap();
        let git = plan.pane(GIT).unwrap();

        assert_eq!(terminal.bounds.x, bounds.x);
        assert_eq!(terminal.bounds.x + terminal.bounds.width, files.bounds.x);
        assert_eq!(files.bounds.x, git.bounds.x);
        assert_eq!(files.bounds.width, git.bounds.width);
        assert_eq!(files.bounds.y + files.bounds.height, git.bounds.y);
        assert_eq!(git.bounds.y + git.bounds.height, bounds.y + bounds.height);

        for pane in &plan.panes {
            assert_eq!(pane.frame.body.x, pane.bounds.x + pane.body_padding.left);
            assert_eq!(pane.frame.status.x, pane.bounds.x);
            assert_eq!(
                pane.frame.body.width + pane.body_padding.x(),
                pane.bounds.width
            );
            assert_eq!(pane.frame.status.width, pane.bounds.width);
            assert_eq!(
                pane.frame.body.y + pane.frame.body.height + pane.body_padding.bottom,
                pane.frame.status.y
            );
            assert_eq!(
                pane.frame.status.y + pane.frame.status.height,
                pane.bounds.y + pane.bounds.height
            );
        }
    }

    #[test]
    fn workspace_splits_share_centered_gaps_and_static_boundaries() {
        let layout = WorkspaceLayoutNode::Split {
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(WorkspaceLayoutNode::Leaf(TERMINAL_A)),
            second: Box::new(WorkspaceLayoutNode::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(WorkspaceLayoutNode::Leaf(FILES)),
                second: Box::new(WorkspaceLayoutNode::Leaf(GIT)),
            }),
        };
        let plan = WorkspaceRegionPlan::resolve(
            &layout,
            Rectangle {
                x: 0.0,
                y: Metrics::HEADER,
                width: 1448.0,
                height: 854.0,
            },
            2.0,
            minimum,
        );
        let upper = plan.pane(FILES).unwrap();
        let lower = plan.pane(GIT).unwrap();
        let left = plan.pane(TERMINAL_A).unwrap();
        assert_eq!(
            upper.body_padding.bottom + lower.body_padding.top,
            Metrics::SPLIT_GAP
        );
        assert_eq!(
            upper.frame.body.x - (left.frame.body.x + left.frame.body.width),
            Metrics::SPLIT_GAP
        );
        assert_eq!(upper.frame.body.x, lower.frame.body.x);
        assert_eq!(upper.body_padding.top, 0.0);
        assert_eq!(lower.body_padding.bottom, 0.0);
        assert_eq!(plan.structural_boundaries.len(), 2);
        assert!(plan.structural_boundaries.iter().all(|boundary| {
            boundary.role == StructuralBoundaryRole::WorkspaceSplit
                && boundary.visual_thickness == Metrics::RESIZE_BOUNDARY_VISUAL
                && boundary.interaction == BoundaryInteraction::Static
        }));
        assert_ne!(
            plan.structural_boundaries[0].id,
            plan.structural_boundaries[1].id
        );
    }
}
