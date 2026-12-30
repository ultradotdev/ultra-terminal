use std::time::{Duration, Instant};

use iced::Rectangle;
use serde::{Deserialize, Serialize};

use super::metrics::Metrics;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum ProjectRailIntent {
    #[default]
    #[serde(alias = "Auto")]
    Pinned,
    #[serde(alias = "Hidden")]
    Unpinned,
}

impl ProjectRailIntent {
    pub const fn is_pinned(self) -> bool {
        matches!(self, Self::Pinned)
    }

    pub const fn toggled(self, can_pin: bool) -> Self {
        match self {
            Self::Pinned => Self::Unpinned,
            Self::Unpinned if can_pin => Self::Pinned,
            Self::Unpinned => Self::Unpinned,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum InspectorIntent {
    #[default]
    Closed,
    Open,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum InspectorUtilityIntent {
    #[default]
    #[serde(alias = "Pinned")]
    FollowInspector,
    Hidden,
    Visible,
}

impl InspectorUtilityIntent {
    pub const fn persistently_visible(self, inspector_open: bool) -> bool {
        matches!(self, Self::Visible) || matches!(self, Self::FollowInspector) && inspector_open
    }

    pub const fn toggled(self, inspector_open: bool) -> Self {
        if self.persistently_visible(inspector_open) {
            Self::Hidden
        } else {
            Self::Visible
        }
    }

    pub const fn inspector_closed(self) -> Self {
        match self {
            Self::Visible => Self::FollowInspector,
            Self::FollowInspector => Self::FollowInspector,
            Self::Hidden => Self::Hidden,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverRevealTransition {
    OpenPreview,
    DismissPreview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverRevealRegion {
    Trigger,
    Surface,
    ContextControl,
}

impl HoverRevealRegion {
    const fn bit(self) -> u8 {
        match self {
            Self::Trigger => 1 << 0,
            Self::Surface => 1 << 1,
            Self::ContextControl => 1 << 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HoverRevealController {
    preview_open: bool,
    hovered_regions: u8,
    focused_regions: u8,
    suppressed_until_trigger_exit: bool,
    open_due: Option<Instant>,
    hide_due: Option<Instant>,
}

impl HoverRevealController {
    pub const fn is_preview_open(self) -> bool {
        self.preview_open
    }

    pub const fn has_pending_timer(self) -> bool {
        self.open_due.is_some() || self.hide_due.is_some()
    }

    pub const fn needs_tick(self) -> bool {
        self.preview_open || self.has_pending_timer()
    }

    pub fn trigger_entered(&mut self, now: Instant, eligible: bool, dwell: Duration) {
        self.set_hovered(HoverRevealRegion::Trigger, true);
        self.hide_due = None;
        if eligible && !self.suppressed_until_trigger_exit && !self.preview_open {
            // A conditionally rendered surface can disappear before Iced emits
            // its exit event. A new trigger dwell starts a fresh ownership cycle.
            self.hovered_regions = HoverRevealRegion::Trigger.bit();
            self.focused_regions = 0;
            self.open_due = Some(now + dwell);
        } else {
            self.open_due = None;
        }
    }

    pub fn trigger_exited(&mut self, now: Instant, dismiss_delay: Duration) {
        self.set_hovered(HoverRevealRegion::Trigger, false);
        self.suppressed_until_trigger_exit = false;
        self.open_due = None;
        self.schedule_preview_dismissal(now, dismiss_delay);
    }

    pub fn surface_entered(&mut self) {
        self.region_entered(HoverRevealRegion::Surface);
    }

    pub fn surface_exited(&mut self, now: Instant, dismiss_delay: Duration) {
        self.region_exited(HoverRevealRegion::Surface, now, dismiss_delay);
    }

    pub fn region_entered(&mut self, region: HoverRevealRegion) {
        self.set_hovered(region, true);
        self.hide_due = None;
    }

    pub fn region_exited(
        &mut self,
        region: HoverRevealRegion,
        now: Instant,
        dismiss_delay: Duration,
    ) {
        self.set_hovered(region, false);
        self.schedule_preview_dismissal(now, dismiss_delay);
    }

    pub fn region_focus_changed(
        &mut self,
        region: HoverRevealRegion,
        focused: bool,
        now: Instant,
        dismiss_delay: Duration,
    ) {
        let bit = region.bit();
        let was_focused = self.focused_regions & bit != 0;
        if was_focused == focused {
            return;
        }
        if focused {
            self.focused_regions |= bit;
            self.hide_due = None;
        } else {
            self.focused_regions &= !bit;
            self.schedule_preview_dismissal(now, dismiss_delay);
        }
    }

    pub fn tick(&mut self, now: Instant, eligible: bool) -> Option<HoverRevealTransition> {
        if !eligible {
            self.open_due = None;
            if self.preview_open {
                self.close_preview();
                return Some(HoverRevealTransition::DismissPreview);
            }
            return None;
        }

        if self.open_due.is_some_and(|deadline| now >= deadline) {
            self.open_due = None;
            if self.is_hovered(HoverRevealRegion::Trigger)
                && !self.suppressed_until_trigger_exit
                && !self.preview_open
            {
                self.open_preview();
                return Some(HoverRevealTransition::OpenPreview);
            }
        }

        if self.hide_due.is_some_and(|deadline| now >= deadline) {
            self.hide_due = None;
            if !self.has_keep_alive_ownership() && self.preview_open {
                self.close_preview();
                return Some(HoverRevealTransition::DismissPreview);
            }
        }
        None
    }

    pub fn open_preview(&mut self) {
        self.preview_open = true;
        self.hovered_regions &= HoverRevealRegion::Trigger.bit();
        self.focused_regions = 0;
        self.open_due = None;
        self.hide_due = None;
    }

    pub fn close_preview(&mut self) {
        self.preview_open = false;
        self.hovered_regions &= HoverRevealRegion::Trigger.bit();
        self.focused_regions = 0;
        self.open_due = None;
        self.hide_due = None;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn suppress_until_trigger_exit(&mut self) {
        self.close_preview();
        self.suppressed_until_trigger_exit = true;
    }

    fn schedule_preview_dismissal(&mut self, now: Instant, dismiss_delay: Duration) {
        if self.preview_open && !self.has_keep_alive_ownership() {
            self.hide_due = Some(now + dismiss_delay);
        }
    }

    const fn is_hovered(self, region: HoverRevealRegion) -> bool {
        self.hovered_regions & region.bit() != 0
    }

    fn set_hovered(&mut self, region: HoverRevealRegion, hovered: bool) {
        let bit = region.bit();
        if hovered {
            self.hovered_regions |= bit;
        } else {
            self.hovered_regions &= !bit;
        }
    }

    const fn has_keep_alive_ownership(self) -> bool {
        self.hovered_regions != 0 || self.focused_regions != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorUtilityReveal {
    #[default]
    Closed,
    HoverPreview,
    InteractivePreview,
}

impl InspectorUtilityReveal {
    pub const fn is_open(self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub const fn is_hover_preview(self) -> bool {
        matches!(self, Self::HoverPreview)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct InspectorUtilityRevealState {
    hover: HoverRevealController,
    interactive: bool,
}

impl InspectorUtilityRevealState {
    pub const fn reveal(self) -> InspectorUtilityReveal {
        if self.interactive && self.hover.is_preview_open() {
            InspectorUtilityReveal::InteractivePreview
        } else if self.hover.is_preview_open() {
            InspectorUtilityReveal::HoverPreview
        } else {
            InspectorUtilityReveal::Closed
        }
    }

    pub const fn has_pending_timer(self) -> bool {
        self.hover.has_pending_timer()
    }

    pub const fn needs_tick(self) -> bool {
        self.hover.needs_tick()
    }

    pub fn open(&mut self, reveal: InspectorUtilityReveal) {
        debug_assert!(reveal.is_open());
        match reveal {
            InspectorUtilityReveal::Closed => unreachable!("open requires a visible reveal"),
            InspectorUtilityReveal::HoverPreview => self.hover.open_preview(),
            InspectorUtilityReveal::InteractivePreview => self.interact(),
        }
    }

    pub fn interact(&mut self) {
        self.hover.open_preview();
        self.interactive = true;
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn trigger_entered(&mut self, now: Instant, structurally_hidden: bool) {
        self.hover.trigger_entered(
            now,
            structurally_hidden,
            Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
        );
    }

    pub fn trigger_exited(&mut self, now: Instant, auto_hide_delay: Duration) {
        self.hover.trigger_exited(now, auto_hide_delay);
    }

    pub fn utility_entered(&mut self) {
        self.hover.surface_entered();
    }

    pub fn utility_exited(&mut self, now: Instant, auto_hide_delay: Duration) {
        self.hover.surface_exited(now, auto_hide_delay);
    }

    pub fn context_entered(&mut self) {
        self.hover.region_entered(HoverRevealRegion::ContextControl);
    }

    pub fn context_exited(&mut self, now: Instant, auto_hide_delay: Duration) {
        self.hover
            .region_exited(HoverRevealRegion::ContextControl, now, auto_hide_delay);
    }

    pub fn context_focus_changed(
        &mut self,
        focused: bool,
        now: Instant,
        auto_hide_delay: Duration,
    ) {
        self.hover.region_focus_changed(
            HoverRevealRegion::ContextControl,
            focused,
            now,
            auto_hide_delay,
        );
    }

    pub fn tick(
        &mut self,
        now: Instant,
        structurally_hidden: bool,
    ) -> Option<HoverRevealTransition> {
        let transition = self.hover.tick(now, structurally_hidden);
        if matches!(transition, Some(HoverRevealTransition::DismissPreview)) {
            self.interactive = false;
        }
        transition
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelPresentation {
    Hidden,
    Docked,
    Overlay,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorUtilityPresentation {
    #[default]
    Hidden,
    DockedInInspector,
    WorkspaceOverlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectRailPresentation {
    Hidden,
    Collapsed,
    Docked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProjectRailReveal {
    #[default]
    Closed,
    HoverPreview,
}

impl ProjectRailReveal {
    pub const fn is_open(self) -> bool {
        !matches!(self, Self::Closed)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ProjectRailRevealState {
    hover: HoverRevealController,
}

impl ProjectRailRevealState {
    pub const fn reveal(self) -> ProjectRailReveal {
        if self.hover.is_preview_open() {
            ProjectRailReveal::HoverPreview
        } else {
            ProjectRailReveal::Closed
        }
    }

    pub const fn has_pending_timer(self) -> bool {
        self.hover.has_pending_timer()
    }

    pub fn open(&mut self, reveal: ProjectRailReveal) {
        debug_assert!(reveal.is_open());
        self.hover.open_preview();
    }

    pub fn close(&mut self) {
        self.hover.close_preview();
    }

    pub fn reset(&mut self) {
        self.hover.reset();
    }

    pub fn trigger_entered(&mut self, now: Instant, base_hidden: bool) {
        self.hover.trigger_entered(
            now,
            base_hidden,
            Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
        );
    }

    pub fn trigger_exited(&mut self, now: Instant, auto_hide_delay: Duration) {
        self.hover.trigger_exited(now, auto_hide_delay);
    }

    pub fn rail_entered(&mut self) {
        self.hover.surface_entered();
    }

    pub fn rail_exited(&mut self, now: Instant, auto_hide_delay: Duration) {
        self.hover.surface_exited(now, auto_hide_delay);
    }

    pub fn suppress_until_trigger_exit(&mut self) {
        self.hover.suppress_until_trigger_exit();
    }

    pub fn tick(&mut self, now: Instant, base_hidden: bool) -> Option<HoverRevealTransition> {
        self.hover.tick(now, base_hidden)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowMetrics {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShellLayout {
    pub project_rail: ProjectRailPresentation,
    pub inspector: PanelPresentation,
    pub project_rail_width: f32,
    pub inspector_width: f32,
    pub terminal_rect: Rectangle,
    pub inspector_rect: Option<Rectangle>,
    pub top_chrome_leading_reservation: f32,
    pub content_height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UtilityLayout {
    pub presentation: InspectorUtilityPresentation,
    pub width: f32,
    pub primary_width: f32,
    /// Whether the persistent utility toggle may reserve layout space.
    pub available: bool,
    pub dock_available: bool,
    /// Whether the utility can be shown transiently over the current workbench.
    pub overlay_available: bool,
}

impl UtilityLayout {
    pub const fn toggle_is_on(self, _reveal: InspectorUtilityReveal) -> bool {
        matches!(
            self.presentation,
            InspectorUtilityPresentation::DockedInInspector
        )
    }
}

impl ShellLayout {
    pub fn resolve(
        window: WindowMetrics,
        rail_intent: ProjectRailIntent,
        inspector_intent: InspectorIntent,
        preferred_project_rail_width: f32,
        preferred_inspector_fraction: f32,
        previous_project_rail: Option<ProjectRailPresentation>,
    ) -> Self {
        let width = window.width.max(Metrics::TERMINAL_MIN_COMPACT);
        let content_height = (window.height - Metrics::HEADER - Metrics::STATUS).max(0.0);

        let responsive_rail_docked = rail_intent.is_pinned()
            && resolve_docked(
                width,
                previous_project_rail,
                Metrics::RAIL_DOCK_THRESHOLD,
                Metrics::RAIL_DOCK_ENTER,
                Metrics::RAIL_DOCK_EXIT,
            );
        let candidate_rail_width =
            Self::expanded_project_rail_width(preferred_project_rail_width, width);
        let structural_minimum = match inspector_intent {
            InspectorIntent::Closed => Metrics::TERMINAL_MIN_COMPACT,
            InspectorIntent::Open => Metrics::TERMINAL_MIN_DOCKED + Metrics::INSPECTOR_MIN,
        };
        let rail_docked =
            responsive_rail_docked && width - candidate_rail_width >= structural_minimum;
        let rail_collapsed =
            rail_intent.is_pinned() && width - Metrics::RAIL_COLLAPSED >= structural_minimum;
        let project_rail = if rail_docked {
            ProjectRailPresentation::Docked
        } else if rail_collapsed {
            ProjectRailPresentation::Collapsed
        } else {
            ProjectRailPresentation::Hidden
        };
        let project_rail_width = match project_rail {
            ProjectRailPresentation::Docked => candidate_rail_width,
            ProjectRailPresentation::Collapsed => Metrics::RAIL_COLLAPSED,
            ProjectRailPresentation::Hidden => 0.0,
        };

        let workbench_width = (width - project_rail_width).max(0.0);
        let inspector = match inspector_intent {
            InspectorIntent::Closed => PanelPresentation::Hidden,
            InspectorIntent::Open => PanelPresentation::Docked,
        };

        let preferred_inspector_fraction = preferred_inspector_fraction.clamp(
            Metrics::INSPECTOR_FRACTION_MIN,
            Metrics::INSPECTOR_FRACTION_MAX,
        );
        let inspector_width = match inspector {
            PanelPresentation::Docked => {
                Self::preferred_inspector_width(workbench_width, preferred_inspector_fraction)
            }
            PanelPresentation::Overlay => unreachable!("Inspector is a structural pane"),
            PanelPresentation::Hidden => 0.0,
        };
        let terminal_width = match inspector {
            PanelPresentation::Docked => workbench_width - inspector_width,
            PanelPresentation::Hidden => workbench_width,
            PanelPresentation::Overlay => unreachable!("Inspector is a structural pane"),
        };

        let terminal_rect = Rectangle {
            x: project_rail_width,
            y: Metrics::HEADER,
            width: terminal_width,
            height: content_height,
        };
        let inspector_rect = match inspector {
            PanelPresentation::Docked => Some(Rectangle {
                x: project_rail_width + terminal_width,
                y: Metrics::HEADER,
                width: inspector_width,
                height: content_height,
            }),
            PanelPresentation::Overlay => unreachable!("Inspector is a structural pane"),
            PanelPresentation::Hidden => None,
        };

        let top_chrome_leading_reservation =
            (Metrics::TOP_CHROME_LEADING_ACTIONS - project_rail_width).max(0.0);
        Self {
            project_rail,
            inspector,
            project_rail_width,
            inspector_width,
            terminal_rect,
            inspector_rect,
            top_chrome_leading_reservation,
            content_height,
        }
    }

    pub fn resolve_utility(
        workbench_width: f32,
        inspector_width: Option<f32>,
        intent: InspectorUtilityIntent,
        reveal: InspectorUtilityReveal,
        previous: Option<InspectorUtilityPresentation>,
    ) -> UtilityLayout {
        Self::resolve_utility_with_fraction(
            workbench_width,
            inspector_width,
            0.5,
            intent,
            reveal,
            previous,
        )
    }

    pub fn resolve_utility_with_fraction(
        workbench_width: f32,
        inspector_width: Option<f32>,
        preferred_inspector_fraction: f32,
        intent: InspectorUtilityIntent,
        reveal: InspectorUtilityReveal,
        previous: Option<InspectorUtilityPresentation>,
    ) -> UtilityLayout {
        Self::resolve_utility_with_auto_hide_width(
            workbench_width,
            inspector_width,
            preferred_inspector_fraction,
            Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_DEFAULT,
            intent,
            reveal,
            previous,
        )
    }

    pub fn resolve_utility_with_auto_hide_width(
        workbench_width: f32,
        inspector_width: Option<f32>,
        preferred_inspector_fraction: f32,
        auto_hide_width: f32,
        intent: InspectorUtilityIntent,
        reveal: InspectorUtilityReveal,
        previous: Option<InspectorUtilityPresentation>,
    ) -> UtilityLayout {
        let reference_width = inspector_width.unwrap_or_else(|| {
            Self::preferred_inspector_width(workbench_width, preferred_inspector_fraction)
        });
        let utility_width = (reference_width * Metrics::UTILITY_WIDTH_RATIO)
            .clamp(Metrics::UTILITY_MIN, Metrics::UTILITY_MAX)
            .min(reference_width);
        let primary_width = inspector_width
            .map(|width| (width - utility_width).max(0.0))
            .unwrap_or(workbench_width);
        let auto_hide_width = Metrics::clamp_inspector_utility_auto_hide_width_px(auto_hide_width);
        let pin_threshold = match previous {
            Some(InspectorUtilityPresentation::DockedInInspector) => {
                auto_hide_width - Metrics::UTILITY_PIN_HYSTERESIS
            }
            _ => auto_hide_width + Metrics::UTILITY_PIN_HYSTERESIS,
        };
        let inspector_open = inspector_width.is_some();
        let persistently_visible = intent.persistently_visible(inspector_open);
        let available = primary_width >= pin_threshold;
        let dock_available = inspector_open && available;
        let overlay_available = utility_width > 0.0 && workbench_width >= utility_width;
        if persistently_visible && dock_available {
            UtilityLayout {
                presentation: InspectorUtilityPresentation::DockedInInspector,
                width: utility_width,
                primary_width,
                available,
                dock_available,
                overlay_available,
            }
        } else if reveal.is_open() && overlay_available {
            UtilityLayout {
                presentation: InspectorUtilityPresentation::WorkspaceOverlay,
                width: utility_width,
                primary_width: inspector_width.unwrap_or(workbench_width),
                available,
                dock_available,
                overlay_available,
            }
        } else {
            UtilityLayout {
                presentation: InspectorUtilityPresentation::Hidden,
                width: utility_width,
                primary_width: inspector_width.unwrap_or(workbench_width),
                available,
                dock_available,
                overlay_available,
            }
        }
    }

    fn preferred_inspector_width(workbench_width: f32, preferred_inspector_fraction: f32) -> f32 {
        let preferred_inspector_fraction = preferred_inspector_fraction.clamp(
            Metrics::INSPECTOR_FRACTION_MIN,
            Metrics::INSPECTOR_FRACTION_MAX,
        );
        let preferred = workbench_width * preferred_inspector_fraction;
        let (terminal_min, inspector_min) =
            if workbench_width >= Metrics::TERMINAL_MIN_DOCKED + Metrics::INSPECTOR_MIN {
                (Metrics::TERMINAL_MIN_DOCKED, Metrics::INSPECTOR_MIN)
            } else {
                let compact = workbench_width / 2.0;
                (compact, compact)
            };
        preferred
            .clamp(
                inspector_min,
                (workbench_width - terminal_min).max(inspector_min),
            )
            .round()
    }

    pub fn expanded_project_rail_width(preferred_width: f32, window_width: f32) -> f32 {
        Metrics::clamp_project_rail_width_px(preferred_width).min(window_width)
    }

    pub fn selected_tab_offset(tab_count: usize, selected_index: usize) -> f32 {
        if tab_count <= 1 {
            0.0
        } else {
            selected_index.min(tab_count - 1) as f32 / (tab_count - 1) as f32
        }
    }
}

fn resolve_docked(
    width: f32,
    previous: Option<ProjectRailPresentation>,
    canonical: f32,
    enter: f32,
    exit: f32,
) -> bool {
    match previous {
        Some(ProjectRailPresentation::Docked) => width >= exit,
        Some(ProjectRailPresentation::Hidden | ProjectRailPresentation::Collapsed) => {
            width >= enter
        }
        None => width >= canonical,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(width: f32) -> WindowMetrics {
        WindowMetrics {
            width,
            height: 900.0,
        }
    }

    fn resolve(width: f32) -> ShellLayout {
        ShellLayout::resolve(
            window(width),
            ProjectRailIntent::Pinned,
            InspectorIntent::Open,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        )
    }

    #[test]
    fn fresh_layout_matches_the_accepted_width_matrix() {
        for width in [1200.0, 1359.0] {
            let layout = resolve(width);
            assert_eq!(
                layout.project_rail,
                if width == 1200.0 {
                    ProjectRailPresentation::Hidden
                } else {
                    ProjectRailPresentation::Collapsed
                }
            );
            assert_eq!(layout.inspector, PanelPresentation::Docked);
            assert!(layout.terminal_rect.width >= Metrics::TERMINAL_MIN_DOCKED);
            assert!(layout.inspector_width >= Metrics::INSPECTOR_MIN);
        }
        let content_constrained = resolve(1360.0);
        assert_eq!(
            content_constrained.project_rail,
            ProjectRailPresentation::Collapsed
        );
        assert!(content_constrained.terminal_rect.width >= Metrics::TERMINAL_MIN_DOCKED);
        assert!(content_constrained.inspector_width >= Metrics::INSPECTOR_MIN);
        let boundary_exact = resolve(1440.0);
        assert_eq!(boundary_exact.project_rail, ProjectRailPresentation::Docked);
        assert_eq!(boundary_exact.inspector, PanelPresentation::Docked);
        let available = resolve(1679.0);
        assert_eq!(available.project_rail, ProjectRailPresentation::Docked);
        assert_eq!(available.inspector, PanelPresentation::Docked);
        for width in [1680.0, 1728.0, 1920.0, 2560.0, 3440.0] {
            let layout = resolve(width);
            assert_eq!(layout.project_rail, ProjectRailPresentation::Docked);
            assert_eq!(layout.inspector, PanelPresentation::Docked);
            assert!(layout.terminal_rect.width >= Metrics::TERMINAL_MIN_DOCKED);
            assert!(layout.inspector_width >= Metrics::INSPECTOR_MIN);
        }
    }

    #[test]
    fn live_resize_uses_hysteresis() {
        let docked = ShellLayout::resolve(
            window(1680.0),
            ProjectRailIntent::Pinned,
            InspectorIntent::Closed,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        );
        let held = ShellLayout::resolve(
            window(1340.0),
            ProjectRailIntent::Pinned,
            InspectorIntent::Closed,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            Some(docked.project_rail),
        );
        assert_eq!(held.project_rail, ProjectRailPresentation::Docked);
        let released = ShellLayout::resolve(
            window(1319.0),
            ProjectRailIntent::Pinned,
            InspectorIntent::Closed,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            Some(held.project_rail),
        );
        assert_eq!(released.project_rail, ProjectRailPresentation::Collapsed);

        for width in [1200.0, 1440.0, 1700.0, 1721.0] {
            assert_eq!(resolve(width).inspector, PanelPresentation::Docked);
        }
    }

    #[test]
    fn opening_the_structural_inspector_reflows_the_terminal() {
        let closed = ShellLayout::resolve(
            window(1680.0),
            ProjectRailIntent::Pinned,
            InspectorIntent::Closed,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        );
        let open = ShellLayout::resolve(
            window(1680.0),
            ProjectRailIntent::Pinned,
            InspectorIntent::Open,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            Some(closed.project_rail),
        );
        assert_eq!(open.inspector, PanelPresentation::Docked);
        assert!(open.terminal_rect.width < closed.terminal_rect.width);
        assert_eq!(
            open.terminal_rect.width + open.inspector_width,
            closed.terminal_rect.width
        );
    }

    #[test]
    fn structural_panes_abut_without_reserving_resize_layout_width() {
        let open = ShellLayout::resolve(
            window(1728.0),
            ProjectRailIntent::Pinned,
            InspectorIntent::Open,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        );
        let inspector = open.inspector_rect.unwrap();
        let workbench_width = 1728.0 - open.project_rail_width;

        assert_eq!(open.terminal_rect.x + open.terminal_rect.width, inspector.x);
        assert_eq!(open.terminal_rect.width + inspector.width, workbench_width);
    }

    #[test]
    fn responsive_region_boundaries_use_stable_logical_pixels() {
        let layout = ShellLayout::resolve(
            window(1441.0),
            ProjectRailIntent::Pinned,
            InspectorIntent::Open,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        );

        assert_eq!(layout.project_rail_width.fract(), 0.0);
        assert_eq!(layout.inspector_width.fract(), 0.0);
    }

    #[test]
    fn pinned_and_hover_preview_share_one_fixed_configured_width() {
        let preferred_width = 296.0;
        for width in [
            1200.0, 1359.0, 1360.0, 1440.0, 1728.0, 1920.0, 2560.0, 3440.0,
        ] {
            let expanded = ShellLayout::expanded_project_rail_width(preferred_width, width);
            assert_eq!(expanded, preferred_width);

            let pinned = ShellLayout::resolve(
                window(width),
                ProjectRailIntent::Pinned,
                InspectorIntent::Closed,
                preferred_width,
                0.5,
                None,
            );
            if pinned.project_rail == ProjectRailPresentation::Docked {
                assert_eq!(pinned.project_rail_width, expanded);
            }
        }
    }

    #[test]
    fn compact_structural_split_preserves_both_work_panes() {
        for width in [1200.0, 1359.0, 1360.0, 1440.0, 1679.0] {
            let layout = resolve(width);
            assert!(
                layout.terminal_rect.width >= Metrics::TERMINAL_MIN_DOCKED,
                "{width}px left only {}px for the terminal",
                layout.terminal_rect.width
            );
            assert!(
                layout.inspector_width >= Metrics::INSPECTOR_MIN,
                "{width}px left only {}px for the Inspector",
                layout.inspector_width
            );
        }
    }

    #[test]
    fn explicit_intents_override_responsive_defaults() {
        let layout = ShellLayout::resolve(
            window(2560.0),
            ProjectRailIntent::Unpinned,
            InspectorIntent::Closed,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        );
        assert_eq!(layout.project_rail, ProjectRailPresentation::Hidden);
        assert_eq!(layout.inspector, PanelPresentation::Hidden);
        assert_eq!(layout.terminal_rect.width, 2560.0);
    }

    #[test]
    fn hidden_project_rail_reserves_the_complete_leading_chrome_cluster() {
        let layout = ShellLayout::resolve(
            window(1440.0),
            ProjectRailIntent::Unpinned,
            InspectorIntent::Closed,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            0.5,
            None,
        );

        assert_eq!(layout.project_rail, ProjectRailPresentation::Hidden);
        assert_eq!(layout.project_rail_width, 0.0);
        assert_eq!(
            layout.top_chrome_leading_reservation,
            Metrics::TOP_CHROME_LEADING_ACTIONS
        );
        assert_eq!(layout.top_chrome_leading_reservation, 196.0);
    }

    #[test]
    fn restored_split_is_clamped_to_content_minima() {
        let narrow = ShellLayout::resolve(
            window(1680.0),
            ProjectRailIntent::Pinned,
            InspectorIntent::Open,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            -10.0,
            None,
        );
        assert!(narrow.inspector_width >= Metrics::INSPECTOR_MIN);
        assert!(narrow.terminal_rect.width >= Metrics::TERMINAL_MIN_DOCKED);

        let wide = ShellLayout::resolve(
            window(3440.0),
            ProjectRailIntent::Pinned,
            InspectorIntent::Open,
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT,
            10.0,
            None,
        );
        assert!(wide.inspector_width >= Metrics::INSPECTOR_MIN);
        assert!(wide.terminal_rect.width >= Metrics::TERMINAL_MIN_DOCKED);
    }

    #[test]
    fn utility_resolves_independently_from_inspector_visibility() {
        let constrained = ShellLayout::resolve_utility(
            1200.0,
            Some(680.0),
            InspectorUtilityIntent::FollowInspector,
            InspectorUtilityReveal::Closed,
            None,
        );
        assert_eq!(
            constrained.presentation,
            InspectorUtilityPresentation::Hidden
        );
        assert_eq!(constrained.primary_width, 680.0);
        assert!(!constrained.dock_available);

        let docked = ShellLayout::resolve_utility(
            1200.0,
            Some(960.0),
            InspectorUtilityIntent::FollowInspector,
            InspectorUtilityReveal::Closed,
            Some(constrained.presentation),
        );
        assert_eq!(
            docked.presentation,
            InspectorUtilityPresentation::DockedInInspector
        );
        assert!(docked.primary_width >= Metrics::PRIMARY_CANVAS_MIN);
        assert!(docked.dock_available);

        let follow_closed = ShellLayout::resolve_utility(
            1200.0,
            None,
            InspectorUtilityIntent::FollowInspector,
            InspectorUtilityReveal::Closed,
            None,
        );
        assert_eq!(
            follow_closed.presentation,
            InspectorUtilityPresentation::Hidden
        );

        let visible_closed = ShellLayout::resolve_utility(
            1200.0,
            None,
            InspectorUtilityIntent::Visible,
            InspectorUtilityReveal::Closed,
            None,
        );
        assert_eq!(
            visible_closed.presentation,
            InspectorUtilityPresentation::Hidden
        );
        assert!(!visible_closed.dock_available);
    }

    #[test]
    fn configured_auto_hide_width_controls_utility_docking() {
        let docked = ShellLayout::resolve_utility_with_auto_hide_width(
            1800.0,
            Some(920.0),
            0.5,
            600.0,
            InspectorUtilityIntent::FollowInspector,
            InspectorUtilityReveal::Closed,
            None,
        );
        assert_eq!(
            docked.presentation,
            InspectorUtilityPresentation::DockedInInspector
        );
        assert!(docked.available);
        assert!(docked.dock_available);

        let hidden = ShellLayout::resolve_utility_with_auto_hide_width(
            1800.0,
            Some(920.0),
            0.5,
            700.0,
            InspectorUtilityIntent::FollowInspector,
            InspectorUtilityReveal::Closed,
            None,
        );
        assert_eq!(hidden.presentation, InspectorUtilityPresentation::Hidden);
        assert!(!hidden.available);
        assert!(!hidden.dock_available);
        assert!(hidden.overlay_available);
        assert_eq!(hidden.width, docked.width);
    }

    #[test]
    fn utility_width_is_stable_when_the_inspector_closes() {
        let workbench_width = 2200.0;
        for preferred_fraction in [0.5, 0.65] {
            let inspector_width =
                ShellLayout::preferred_inspector_width(workbench_width, preferred_fraction);
            let inspector_open = ShellLayout::resolve_utility_with_fraction(
                workbench_width,
                Some(inspector_width),
                preferred_fraction,
                InspectorUtilityIntent::FollowInspector,
                InspectorUtilityReveal::Closed,
                None,
            );
            let inspector_closed = ShellLayout::resolve_utility_with_fraction(
                workbench_width,
                None,
                preferred_fraction,
                InspectorUtilityIntent::Visible,
                InspectorUtilityReveal::Closed,
                None,
            );

            assert_eq!(inspector_open.width, inspector_closed.width);
        }
    }

    #[test]
    fn requested_utility_never_floats_automatically_beside_an_open_inspector() {
        for intent in [
            InspectorUtilityIntent::FollowInspector,
            InspectorUtilityIntent::Visible,
        ] {
            let constrained = ShellLayout::resolve_utility(
                1200.0,
                Some(680.0),
                intent,
                InspectorUtilityReveal::Closed,
                Some(InspectorUtilityPresentation::DockedInInspector),
            );
            assert_eq!(
                constrained.presentation,
                InspectorUtilityPresentation::Hidden
            );
            assert!(!constrained.dock_available);
        }
    }

    #[test]
    fn constrained_utility_keeps_transient_hover_and_interactive_previews() {
        let preview = ShellLayout::resolve_utility(
            1200.0,
            Some(680.0),
            InspectorUtilityIntent::Visible,
            InspectorUtilityReveal::HoverPreview,
            Some(InspectorUtilityPresentation::Hidden),
        );
        assert_eq!(
            preview.presentation,
            InspectorUtilityPresentation::WorkspaceOverlay
        );
        assert!(!preview.available);
        assert!(!preview.dock_available);
        assert!(preview.overlay_available);

        let interactive = ShellLayout::resolve_utility(
            1200.0,
            Some(680.0),
            InspectorUtilityIntent::Visible,
            InspectorUtilityReveal::InteractivePreview,
            Some(InspectorUtilityPresentation::Hidden),
        );
        assert_eq!(
            interactive.presentation,
            InspectorUtilityPresentation::WorkspaceOverlay
        );
        assert!(!interactive.available);
        assert!(!interactive.dock_available);
        assert!(interactive.overlay_available);
    }

    #[test]
    fn sufficient_width_redocks_a_latched_requested_utility() {
        let utility = ShellLayout::resolve_utility(
            1600.0,
            Some(960.0),
            InspectorUtilityIntent::Visible,
            InspectorUtilityReveal::InteractivePreview,
            Some(InspectorUtilityPresentation::WorkspaceOverlay),
        );
        assert_eq!(
            utility.presentation,
            InspectorUtilityPresentation::DockedInInspector
        );
        assert!(utility.dock_available);
    }

    #[test]
    fn utility_toggle_excludes_constraint_hidden_and_hover_preview_states() {
        let hidden = ShellLayout::resolve_utility(
            1200.0,
            Some(680.0),
            InspectorUtilityIntent::Visible,
            InspectorUtilityReveal::Closed,
            None,
        );
        let preview = ShellLayout::resolve_utility(
            1200.0,
            Some(680.0),
            InspectorUtilityIntent::Visible,
            InspectorUtilityReveal::HoverPreview,
            None,
        );
        let latched = ShellLayout::resolve_utility(
            1200.0,
            Some(680.0),
            InspectorUtilityIntent::Visible,
            InspectorUtilityReveal::InteractivePreview,
            None,
        );
        assert!(!hidden.toggle_is_on(InspectorUtilityReveal::Closed));
        assert!(!preview.toggle_is_on(InspectorUtilityReveal::HoverPreview));
        assert!(!latched.toggle_is_on(InspectorUtilityReveal::InteractivePreview));
    }

    #[test]
    fn utility_hover_preview_always_overlays_without_reflow() {
        let hidden = ShellLayout::resolve_utility(
            960.0,
            Some(960.0),
            InspectorUtilityIntent::Hidden,
            InspectorUtilityReveal::Closed,
            None,
        );
        let preview = ShellLayout::resolve_utility(
            960.0,
            Some(960.0),
            InspectorUtilityIntent::Hidden,
            InspectorUtilityReveal::HoverPreview,
            Some(hidden.presentation),
        );
        assert_eq!(hidden.presentation, InspectorUtilityPresentation::Hidden);
        assert_eq!(
            preview.presentation,
            InspectorUtilityPresentation::WorkspaceOverlay
        );
        assert_eq!(hidden.primary_width, preview.primary_width);
        assert_eq!(hidden.dock_available, preview.dock_available);
    }

    #[test]
    fn legacy_pinned_utility_intent_loads_as_follow_inspector() {
        let intent: InspectorUtilityIntent = serde_json::from_str("\"Pinned\"").unwrap();
        assert_eq!(intent, InspectorUtilityIntent::FollowInspector);
    }

    #[test]
    fn utility_intent_toggle_distinguishes_follow_from_independent_visibility() {
        assert_eq!(
            InspectorUtilityIntent::FollowInspector.toggled(true),
            InspectorUtilityIntent::Hidden
        );
        assert_eq!(
            InspectorUtilityIntent::FollowInspector.toggled(false),
            InspectorUtilityIntent::Visible
        );
        assert_eq!(
            InspectorUtilityIntent::Visible.toggled(false),
            InspectorUtilityIntent::Hidden
        );
    }

    #[test]
    fn explicit_inspector_close_hides_independent_utility_without_forgetting_it() {
        assert_eq!(
            InspectorUtilityIntent::Visible.inspector_closed(),
            InspectorUtilityIntent::FollowInspector
        );
        assert_eq!(
            InspectorUtilityIntent::FollowInspector.inspector_closed(),
            InspectorUtilityIntent::FollowInspector
        );
        assert_eq!(
            InspectorUtilityIntent::Hidden.inspector_closed(),
            InspectorUtilityIntent::Hidden
        );

        let remembered = InspectorUtilityIntent::Visible.inspector_closed();
        let closed = ShellLayout::resolve_utility(
            1400.0,
            None,
            remembered,
            InspectorUtilityReveal::Closed,
            None,
        );
        let reopened = ShellLayout::resolve_utility(
            1400.0,
            Some(900.0),
            remembered,
            InspectorUtilityReveal::Closed,
            None,
        );
        assert_eq!(closed.presentation, InspectorUtilityPresentation::Hidden);
        assert_eq!(
            reopened.presentation,
            InspectorUtilityPresentation::DockedInInspector
        );
    }

    #[test]
    fn hover_reveal_controller_enforces_dwell_exit_and_eligibility() {
        let start = Instant::now();
        let dwell = Duration::from_millis(120);
        let dismiss = Duration::from_millis(500);

        for (exit_before_dwell, eligible_at_tick, expected) in [
            (false, true, Some(HoverRevealTransition::OpenPreview)),
            (true, true, None),
            (false, false, None),
        ] {
            let mut controller = HoverRevealController::default();
            controller.trigger_entered(start, true, dwell);
            if exit_before_dwell {
                controller.trigger_exited(start + Duration::from_millis(50), dismiss);
            }
            assert_eq!(controller.tick(start + dwell, eligible_at_tick), expected);
        }
    }

    #[test]
    fn hover_reveal_controller_treats_trigger_and_surface_as_one_region() {
        let start = Instant::now();
        let dwell = Duration::from_millis(120);
        let dismiss = Duration::from_millis(500);
        let mut controller = HoverRevealController::default();

        controller.trigger_entered(start, true, dwell);
        assert_eq!(
            controller.tick(start + dwell, true),
            Some(HoverRevealTransition::OpenPreview)
        );
        controller.trigger_exited(start + dwell, dismiss);
        controller.surface_entered();
        assert!(!controller.has_pending_timer());

        controller.surface_exited(start + Duration::from_millis(300), dismiss);
        controller.surface_entered();
        assert!(!controller.has_pending_timer());
        controller.surface_exited(start + Duration::from_millis(400), dismiss);
        assert_eq!(
            controller.tick(start + Duration::from_millis(400) + dismiss, true),
            Some(HoverRevealTransition::DismissPreview)
        );
    }

    #[test]
    fn hover_reveal_context_control_keeps_preview_open_without_pinning_it() {
        let start = Instant::now();
        let dwell = Duration::from_millis(120);
        let dismiss = Duration::from_millis(500);
        let mut controller = HoverRevealController::default();

        controller.trigger_entered(start, true, dwell);
        assert_eq!(
            controller.tick(start + dwell, true),
            Some(HoverRevealTransition::OpenPreview)
        );
        controller.trigger_exited(start + dwell, dismiss);
        controller.region_entered(HoverRevealRegion::ContextControl);
        assert_eq!(
            controller.tick(start + dwell + dismiss, true),
            None,
            "context hover must cancel dismissal"
        );

        controller.region_focus_changed(
            HoverRevealRegion::ContextControl,
            true,
            start + dwell + dismiss,
            dismiss,
        );
        controller.region_exited(
            HoverRevealRegion::ContextControl,
            start + dwell + dismiss,
            dismiss,
        );
        assert_eq!(
            controller.tick(start + dwell + dismiss * 2, true),
            None,
            "context focus must keep the preview open"
        );

        controller.region_focus_changed(
            HoverRevealRegion::ContextControl,
            false,
            start + dwell + dismiss * 2,
            dismiss,
        );
        assert_eq!(
            controller.tick(start + dwell + dismiss * 3, true),
            Some(HoverRevealTransition::DismissPreview)
        );
    }

    #[test]
    fn repeated_unfocused_polls_do_not_postpone_preview_dismissal() {
        let start = Instant::now();
        let dismiss = Duration::from_millis(500);
        let mut controller = HoverRevealController::default();

        controller.open_preview();
        controller.region_focus_changed(HoverRevealRegion::ContextControl, true, start, dismiss);
        controller.region_focus_changed(HoverRevealRegion::ContextControl, false, start, dismiss);
        controller.region_focus_changed(
            HoverRevealRegion::ContextControl,
            false,
            start + dismiss / 2,
            dismiss,
        );

        assert_eq!(
            controller.tick(start + dismiss, true),
            Some(HoverRevealTransition::DismissPreview),
            "polling an unchanged focus state must not restart the dismissal timer"
        );
    }

    #[test]
    fn hover_reveal_controller_reset_and_fresh_dwell_clear_stale_surface_ownership() {
        let start = Instant::now();
        let dwell = Duration::from_millis(120);
        let dismiss = Duration::from_millis(500);
        let mut controller = HoverRevealController::default();

        controller.open_preview();
        controller.surface_entered();
        controller.reset();
        assert!(!controller.is_preview_open());
        assert!(!controller.has_pending_timer());

        controller.trigger_entered(start, true, dwell);
        assert_eq!(
            controller.tick(start + dwell, true),
            Some(HoverRevealTransition::OpenPreview)
        );
        controller.trigger_exited(start + dwell, dismiss);
        assert_eq!(
            controller.tick(start + dwell + dismiss, true),
            Some(HoverRevealTransition::DismissPreview)
        );
    }

    #[test]
    fn hover_reveal_controller_suppresses_until_the_trigger_exits() {
        let start = Instant::now();
        let dwell = Duration::from_millis(120);
        let mut controller = HoverRevealController::default();

        controller.trigger_entered(start, false, dwell);
        controller.suppress_until_trigger_exit();
        controller.trigger_entered(start, true, dwell);
        assert_eq!(controller.tick(start + dwell, true), None);

        controller.trigger_exited(start + dwell, Duration::ZERO);
        controller.trigger_entered(start + dwell, true, dwell);
        assert_eq!(
            controller.tick(start + dwell + dwell, true),
            Some(HoverRevealTransition::OpenPreview)
        );
    }

    #[test]
    fn utility_hover_preview_uses_dwell_and_delayed_dismissal() {
        let start = Instant::now();
        let mut state = InspectorUtilityRevealState::default();
        state.trigger_entered(start, true);
        assert_eq!(
            state.tick(
                start + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS - 1),
                true,
            ),
            None
        );
        assert_eq!(
            state.tick(
                start + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
                true,
            ),
            Some(HoverRevealTransition::OpenPreview)
        );
        state.trigger_exited(start, Duration::from_millis(500));
        assert_eq!(state.tick(start + Duration::from_millis(499), true), None);
        assert_eq!(
            state.tick(start + Duration::from_millis(500), true),
            Some(HoverRevealTransition::DismissPreview)
        );
    }

    #[test]
    fn utility_hover_preview_tracks_trigger_panel_and_exit_as_one_hover_region() {
        let start = Instant::now();
        let delay = Duration::from_millis(Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS);
        let mut state = InspectorUtilityRevealState::default();
        state.trigger_entered(start, true);
        assert_eq!(
            state.tick(
                start + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
                true,
            ),
            Some(HoverRevealTransition::OpenPreview)
        );

        state.trigger_exited(start + Duration::from_millis(130), delay);
        state.utility_entered();
        assert!(!state.has_pending_timer());

        state.utility_exited(start + Duration::from_millis(300), delay);
        assert_eq!(
            state.tick(
                start + Duration::from_millis(300) + delay - Duration::from_millis(1),
                true,
            ),
            None
        );
        assert_eq!(
            state.tick(start + Duration::from_millis(300) + delay, true),
            Some(HoverRevealTransition::DismissPreview)
        );
    }

    #[test]
    fn fresh_hover_preview_cannot_inherit_stale_utility_hover_ownership() {
        let start = Instant::now();
        let delay = Duration::from_millis(Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS);
        let mut state = InspectorUtilityRevealState::default();
        state.open(InspectorUtilityReveal::HoverPreview);
        state.utility_entered();
        state.close();

        state.trigger_entered(start, true);
        state.tick(
            start + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
            true,
        );
        state.trigger_exited(start + Duration::from_millis(200), delay);

        assert_eq!(
            state.tick(start + Duration::from_millis(200) + delay, true),
            Some(HoverRevealTransition::DismissPreview)
        );
    }

    #[test]
    fn closing_utility_preview_clears_hover_and_pending_timers() {
        let start = Instant::now();
        let mut state = InspectorUtilityRevealState::default();
        state.open(InspectorUtilityReveal::HoverPreview);
        state.trigger_entered(start, true);
        assert_eq!(
            state.tick(
                start + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
                true,
            ),
            None
        );
        assert_eq!(state.reveal(), InspectorUtilityReveal::HoverPreview);

        state.close();
        assert_eq!(state.reveal(), InspectorUtilityReveal::Closed);
        assert!(!state.has_pending_timer());
    }

    #[test]
    fn interactive_utility_dismisses_after_every_region_is_released() {
        let start = Instant::now();
        let delay = Duration::from_millis(Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS);
        let mut state = InspectorUtilityRevealState::default();
        state.open(InspectorUtilityReveal::HoverPreview);
        state.interact();
        assert_eq!(state.reveal(), InspectorUtilityReveal::InteractivePreview);

        state.trigger_exited(start, delay);
        state.utility_exited(start, delay);
        assert_eq!(
            state.tick(start + delay, true),
            Some(HoverRevealTransition::DismissPreview)
        );
        assert_eq!(state.reveal(), InspectorUtilityReveal::Closed);
    }

    #[test]
    fn collapsed_rail_yields_to_open_inspector_content_minima() {
        let constrained = resolve(1200.0);
        assert_eq!(constrained.project_rail, ProjectRailPresentation::Hidden);
        assert_eq!(constrained.project_rail_width, 0.0);

        let available = resolve(1359.0);
        assert_eq!(available.project_rail, ProjectRailPresentation::Collapsed);
        assert_eq!(available.project_rail_width, Metrics::RAIL_COLLAPSED);
        assert!(available.terminal_rect.width >= Metrics::TERMINAL_MIN_DOCKED);
        assert!(available.inspector_width >= Metrics::INSPECTOR_MIN);
    }

    #[test]
    fn overlay_presentation_is_transient_and_non_reflowing() {
        let layout = resolve(1200.0);
        let terminal = layout.terminal_rect;
        let inspector = layout.inspector_rect;
        let reveal = ProjectRailReveal::HoverPreview;
        assert!(reveal.is_open());
        assert_eq!(layout.terminal_rect, terminal);
        assert_eq!(layout.inspector_rect, inspector);
        assert_eq!(layout.project_rail, ProjectRailPresentation::Hidden);
    }

    #[test]
    fn hover_preview_requires_the_full_trigger_dwell() {
        let now = Instant::now();
        let mut state = ProjectRailRevealState::default();
        state.trigger_entered(now, true);

        assert!(state.has_pending_timer());
        assert_eq!(
            state.tick(
                now + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS - 1),
                true,
            ),
            None
        );
        assert_eq!(state.reveal(), ProjectRailReveal::Closed);
        assert_eq!(
            state.tick(
                now + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
                true,
            ),
            Some(HoverRevealTransition::OpenPreview)
        );
        assert_eq!(state.reveal(), ProjectRailReveal::HoverPreview);
    }

    #[test]
    fn leaving_the_trigger_before_dwell_cancels_preview() {
        let now = Instant::now();
        let mut state = ProjectRailRevealState::default();
        state.trigger_entered(now, true);
        state.trigger_exited(
            now + Duration::from_millis(50),
            Duration::from_millis(Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS),
        );

        assert!(!state.has_pending_timer());
        assert_eq!(
            state.tick(
                now + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
                true,
            ),
            None
        );
        assert_eq!(state.reveal(), ProjectRailReveal::Closed);
    }

    #[test]
    fn moving_from_trigger_to_preview_cancels_pending_dismissal() {
        let now = Instant::now();
        let delay = Duration::from_millis(Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS);
        let mut state = ProjectRailRevealState::default();
        state.trigger_entered(now, true);
        state.tick(
            now + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
            true,
        );
        state.trigger_exited(now, delay);
        assert!(state.has_pending_timer());

        state.rail_entered();
        assert!(!state.has_pending_timer());
        assert_eq!(state.tick(now + delay, true), None);
        assert_eq!(state.reveal(), ProjectRailReveal::HoverPreview);
    }

    #[test]
    fn hover_preview_dismisses_only_after_the_configured_delay() {
        let now = Instant::now();
        let delay = Duration::from_millis(700);
        let mut state = ProjectRailRevealState::default();
        state.open(ProjectRailReveal::HoverPreview);
        state.rail_entered();
        state.rail_exited(now, delay);

        assert_eq!(
            state.tick(now + delay - Duration::from_millis(1), true),
            None
        );
        assert_eq!(state.reveal(), ProjectRailReveal::HoverPreview);
        assert_eq!(
            state.tick(now + delay, true),
            Some(HoverRevealTransition::DismissPreview)
        );
        assert_eq!(state.reveal(), ProjectRailReveal::Closed);
    }

    #[test]
    fn pinned_intent_is_independent_from_transient_preview_visibility() {
        assert!(ProjectRailIntent::Pinned.is_pinned());
        assert!(!ProjectRailIntent::Unpinned.is_pinned());
        assert_eq!(
            ProjectRailIntent::Unpinned.toggled(true),
            ProjectRailIntent::Pinned
        );
        assert_eq!(
            ProjectRailIntent::Pinned.toggled(true),
            ProjectRailIntent::Unpinned
        );
        assert_eq!(
            ProjectRailIntent::Unpinned.toggled(false),
            ProjectRailIntent::Unpinned
        );
    }

    #[test]
    fn explicit_unpin_suppresses_hover_until_the_pointer_reenters() {
        let now = Instant::now();
        let mut state = ProjectRailRevealState::default();
        state.trigger_entered(now, false);
        state.suppress_until_trigger_exit();
        state.close();

        assert!(!state.has_pending_timer());
        assert_eq!(
            state.tick(
                now + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
                true,
            ),
            None
        );

        state.trigger_exited(now, Duration::ZERO);
        state.trigger_entered(now, true);
        assert_eq!(
            state.tick(
                now + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
                true,
            ),
            Some(HoverRevealTransition::OpenPreview)
        );
    }

    #[test]
    fn responsive_visibility_prevents_a_stale_hover_open() {
        let now = Instant::now();
        let mut state = ProjectRailRevealState::default();
        state.trigger_entered(now, true);
        assert_eq!(
            state.tick(
                now + Duration::from_millis(Metrics::PROJECT_RAIL_HOVER_DWELL_MS),
                false,
            ),
            None
        );
        assert_eq!(state.reveal(), ProjectRailReveal::Closed);
    }
}
