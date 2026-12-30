use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum UiDensity {
    Compact,
    #[default]
    Standard,
    Spacious,
}

impl UiDensity {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Spacious];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Standard => "Standard",
            Self::Spacious => "Spacious",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedMetrics {
    pub dense_row: f32,
    pub control: f32,
    pub panel_padding: f32,
    pub control_gap: f32,
}

impl ResolvedMetrics {
    pub const fn workspace_header_height(self) -> f32 {
        self.control + Metrics::SPACE_1 * 2.0
    }

    pub const fn for_density(density: UiDensity) -> Self {
        match density {
            UiDensity::Compact => Self {
                dense_row: 24.0,
                control: 28.0,
                panel_padding: 8.0,
                control_gap: 4.0,
            },
            UiDensity::Standard => Self {
                dense_row: 28.0,
                control: 32.0,
                panel_padding: 12.0,
                control_gap: 8.0,
            },
            UiDensity::Spacious => Self {
                dense_row: 32.0,
                control: 36.0,
                panel_padding: 16.0,
                control_gap: 12.0,
            },
        }
    }
}

static UI_DENSITY: AtomicU8 = AtomicU8::new(1);

pub fn set_density(density: UiDensity) {
    UI_DENSITY.store(
        match density {
            UiDensity::Compact => 0,
            UiDensity::Standard => 1,
            UiDensity::Spacious => 2,
        },
        Ordering::Relaxed,
    );
}

pub fn density() -> UiDensity {
    match UI_DENSITY.load(Ordering::Relaxed) {
        0 => UiDensity::Compact,
        2 => UiDensity::Spacious,
        _ => UiDensity::Standard,
    }
}

pub fn resolved() -> ResolvedMetrics {
    ResolvedMetrics::for_density(density())
}

pub struct Metrics;

impl Metrics {
    pub const BRAND_MARK: f32 = 20.0;
    pub const HAIRLINE: f32 = 1.0;
    pub const SPACE_1: f32 = 4.0;
    pub const SPACE_2: f32 = 8.0;
    pub const SPACE_3: f32 = 12.0;
    pub const SPACE_4: f32 = 16.0;
    pub const SPACE_5: f32 = 24.0;
    pub const SPACE_6: f32 = 32.0;
    pub const CONTROL_INLINE_GAP: f32 = Self::SPACE_1;
    pub const CONTROL_GROUP_GAP: f32 = Self::SPACE_4;
    pub const EXCLUSIVE_CONTROL_INSET: f32 = 2.0;
    pub const RADIUS_CONTROL: f32 = 4.0;
    pub const RADIUS_OVERLAY: f32 = 8.0;
    pub const WORKSPACE_RADIUS: f32 = Self::RADIUS_OVERLAY;
    pub const SPLIT_GAP: f32 = Self::SPACE_1;
    pub const CONTENT_PADDING: f32 = Self::SPACE_2;

    pub fn content_extent(extent: f32) -> f32 {
        (extent - 2.0 * Self::CONTENT_PADDING).max(0.0)
    }
    pub const CONTROL: f32 = 32.0;
    pub const HEADER: f32 = 46.0;
    pub const ICON: f32 = 16.0;
    pub const PROJECT_ROW: f32 = 68.0;
    pub const SELECTION_INDICATOR: f32 = 2.0;
    pub const POPOVER_GAP: f32 = Self::SPACE_1;
    pub const POPOVER_SAFETY_INSET: f32 = Self::SPACE_2;
    pub const PROJECT_POPOVER_MAX_WIDTH: f32 = 248.0;
    pub const SEGMENT_WIDTH: f32 = 88.0;
    pub const INSPECTOR_MODE_WIDTH: f32 = Self::CONTROL * 3.0 + Self::EXCLUSIVE_CONTROL_INSET * 2.0;
    pub const INSPECTOR_VISIBILITY_CLUSTER_WIDTH: f32 =
        Self::CONTROL + Self::CONTROL_INLINE_GAP + Self::CONTROL;
    pub const INSPECTOR_ACTION_CLUSTER_WIDTH: f32 = Self::INSPECTOR_MODE_WIDTH
        + Self::CONTROL_INLINE_GAP
        + Self::INSPECTOR_VISIBILITY_CLUSTER_WIDTH;
    pub const OVERLAY_MENU_WIDTH: f32 = 280.0;
    pub const DIALOG_WIDTH: f32 = 480.0;
    pub const TOAST_WIDTH: f32 = 360.0;
    pub const QUICK_OPEN_WIDTH: f32 = 720.0;
    pub const QUICK_OPEN_RESULTS_HEIGHT: f32 = 280.0;
    pub const GALLERY_MAX_WIDTH: f32 = 1120.0;
    pub const GALLERY_EMPTY_HEIGHT: f32 = 180.0;
    pub const GALLERY_CODE_HEIGHT: f32 = 240.0;
    pub const DESIGN_LAB_SHELL_HEIGHT: f32 = 320.0;
    pub const DOCUMENT_MAX: f32 = 880.0;
    pub const DOCUMENT_PATH_COMPACT_WIDTH: f32 = 520.0;
    pub const DIFF_GUTTER_TRAILING_GAP: f32 = 4.0;
    pub const DIFF_HUNK_HEADER: f32 = 40.0;
    pub const DIFF_SIDE_BY_SIDE_MIN: f32 = 880.0;
    pub const DIFF_SCROLLBAR: f32 = 10.0;
    pub const GIT_REVIEW_SCROLLBAR_GAP: f32 = Self::SPACE_2;
    pub const GIT_REVIEW_HEADER: f32 = Self::CONTROL + Self::SPACE_1 * 2.0;
    pub const COMMAND_PALETTE_ROW: f32 = 52.0;
    pub const COMMAND_PALETTE_VISIBLE_ROWS_DEFAULT: usize = 5;
    pub const COMMAND_PALETTE_VISIBLE_ROWS_MIN: usize = 3;
    pub const COMMAND_PALETTE_VISIBLE_ROWS_MAX: usize = 10;
    pub const COMMAND_PALETTE_VISIBLE_ROWS_STEP: usize = 1;
    pub const PREFERENCES_NUMERIC_SAVE_DEBOUNCE_MS: u64 = 500;
    pub const GIT_REVIEW_ACTION_COUNT: f32 = 3.0;
    pub const GIT_REVIEW_METADATA_ACTION_GAP: f32 = Self::SPACE_2;
    pub const GIT_REVIEW_ACTIONS_WIDTH: f32 = Self::CONTROL * Self::GIT_REVIEW_ACTION_COUNT
        + Self::CONTROL_INLINE_GAP * (Self::GIT_REVIEW_ACTION_COUNT - 1.0);
    pub const GIT_UTILITY_ROW: f32 = Self::CONTROL + Self::SPACE_1 * 2.0;
    pub const MODAL_MULTILINE_FIELD_HEIGHT: f32 = 192.0;
    pub const MODAL_MULTILINE_LINE_HEIGHT: f32 = Typography::PRIMARY * 1.4;
    pub const CODE_CHARACTER_ESTIMATE: f32 = 7.2;
    pub const PREFERENCES_NAV_WIDTH: f32 = 232.0;
    pub const PREFERENCES_CONTENT_MAX: f32 = 760.0;
    pub const SETTING_ROW: f32 = 64.0;
    pub const SWATCH: f32 = 20.0;
    pub const TREE_INDENT: f32 = 12.0;
    pub const TREE_MAX_DEPTH: usize = 8;
    pub const PATH_DISPLAY_MAX_CHARS: usize = 44;
    pub const PATH_TAIL_COMPONENTS: usize = 2;
    pub const PROJECT_PATH_MIN_CHARS: usize = 24;
    pub const UX_TEXT_CHARACTER_ESTIMATE: f32 = 6.4;
    pub const PROJECT_ROW_TEXT_HORIZONTAL_RESERVATION: f32 = Self::CONTROL + Self::SPACE_3 * 3.0;
    pub const FONT_SIZE_MIN: f32 = 9.0;
    pub const FONT_SIZE_MAX: f32 = 24.0;
    pub const FONT_SIZE_STEP: f32 = 1.0;
    pub const SCROLLBACK_MIN: usize = 1_000;
    pub const SCROLLBACK_MAX: usize = 200_000;
    pub const SCROLLBACK_STEP: usize = 1_000;
    pub const RESIZE_BOUNDARY_VISUAL: f32 = 1.0;
    pub const RESIZE_BOUNDARY_HIT: f32 = 10.0;
    pub const PROJECT_RAIL_WIDTH_DEFAULT: f32 = 280.0;
    pub const PROJECT_RAIL_WIDTH_MIN: f32 = 240.0;
    pub const PROJECT_RAIL_WIDTH_MAX: f32 = 360.0;
    pub const PROJECT_RAIL_WIDTH_STEP: f32 = 8.0;
    pub const NORMAL_WINDOW_WIDTH_STEP: f32 = 80.0;
    pub const NORMAL_WINDOW_HEIGHT_STEP: f32 = 40.0;
    pub const RAIL_COLLAPSED: f32 = 52.0;
    pub const RAIL_COLLAPSED_INSET: f32 = (Self::RAIL_COLLAPSED - Self::CONTROL) / 2.0;
    pub const RAIL_DOCK_THRESHOLD: f32 = 1360.0;
    pub const RAIL_DOCK_ENTER: f32 = 1400.0;
    pub const RAIL_DOCK_EXIT: f32 = 1320.0;
    pub const INSPECTOR_MIN: f32 = 560.0;
    pub const INSPECTOR_FRACTION_MIN: f32 = 0.35;
    pub const INSPECTOR_FRACTION_MAX: f32 = 0.65;
    pub const TERMINAL_MIN_COMPACT: f32 = 520.0;
    pub const TERMINAL_MIN_DOCKED: f32 = 600.0;
    pub const PRIMARY_CANVAS_MIN: f32 = 560.0;
    pub const INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_DEFAULT: f32 = Self::PRIMARY_CANVAS_MIN;
    pub const INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_MIN: f32 = 400.0;
    pub const INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_MAX: f32 = 800.0;
    pub const INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_STEP: f32 = 20.0;
    pub const UTILITY_PIN_HYSTERESIS: f32 = 24.0;
    pub const UTILITY_MIN: f32 = 272.0;
    pub const UTILITY_MAX: f32 = 320.0;
    pub const UTILITY_WIDTH_RATIO: f32 = 0.20;
    pub const TAB_LABEL: f32 = 132.0;
    pub const CONTENT_TAB_LABEL: f32 = 148.0;
    pub const TAB_CLOSE: f32 = 32.0;
    pub const TAB_TRAILING_INSET: f32 = (Self::HEADER - Self::TAB_CLOSE) / 2.0;
    pub const CONTENT_TAB_TRAILING_INSET: f32 = (Self::HEADER - Self::TAB_CLOSE) / 2.0;
    pub const TAB_WIDTH: f32 = Self::TAB_LABEL + Self::TAB_CLOSE + Self::TAB_TRAILING_INSET;
    pub const CONTENT_TAB_WIDTH: f32 =
        Self::CONTENT_TAB_LABEL + Self::TAB_CLOSE + Self::CONTENT_TAB_TRAILING_INSET;
    pub const TAB_STRIP_LEADING_INSET: f32 = Self::SPACE_2;
    pub const TAB_GAP: f32 = Self::SPACE_1;
    pub const TAB_NAVIGATOR_SLOT: f32 = Self::CONTROL;
    pub const STATUS: f32 = 32.0;
    pub const TOAST_BOTTOM_INSET: f32 = Self::STATUS + Self::SPACE_4;
    pub const TITLEBAR_TRAFFIC_LIGHTS_SAFE: f32 = 76.0;
    /// Ultra brand, Project Rail, and Open Project controls in the leading chrome cluster.
    pub const TOP_CHROME_LEADING_CONTROL_COUNT: f32 = 3.0;
    pub const TOP_CHROME_LEADING_ACTIONS: f32 = Self::TITLEBAR_TRAFFIC_LIGHTS_SAFE
        + Self::CONTROL_GROUP_GAP
        + Self::CONTROL * Self::TOP_CHROME_LEADING_CONTROL_COUNT
        + Self::CONTROL_INLINE_GAP * (Self::TOP_CHROME_LEADING_CONTROL_COUNT - 1.0);
    pub const PROJECT_RAIL_HOVER_DWELL_MS: u64 = 120;
    pub const PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS: u64 = 500;
    pub const PROJECT_RAIL_AUTO_HIDE_MIN_MS: u64 = 200;
    pub const PROJECT_RAIL_AUTO_HIDE_MAX_MS: u64 = 2_000;
    pub const PROJECT_RAIL_AUTO_HIDE_STEP_MS: u64 = 100;

    pub const fn clamp_command_palette_visible_rows(rows: usize) -> usize {
        if rows < Self::COMMAND_PALETTE_VISIBLE_ROWS_MIN {
            Self::COMMAND_PALETTE_VISIBLE_ROWS_MIN
        } else if rows > Self::COMMAND_PALETTE_VISIBLE_ROWS_MAX {
            Self::COMMAND_PALETTE_VISIBLE_ROWS_MAX
        } else {
            rows
        }
    }

    pub const fn clamp_project_rail_auto_hide_delay_ms(delay_ms: u64) -> u64 {
        if delay_ms < Self::PROJECT_RAIL_AUTO_HIDE_MIN_MS {
            Self::PROJECT_RAIL_AUTO_HIDE_MIN_MS
        } else if delay_ms > Self::PROJECT_RAIL_AUTO_HIDE_MAX_MS {
            Self::PROJECT_RAIL_AUTO_HIDE_MAX_MS
        } else {
            delay_ms
        }
    }

    pub fn clamp_inspector_utility_auto_hide_width_px(width: f32) -> f32 {
        if width.is_finite() {
            width.clamp(
                Self::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_MIN,
                Self::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_MAX,
            )
        } else {
            Self::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_DEFAULT
        }
    }

    pub fn project_popover_width(rail_width: f32) -> f32 {
        (rail_width - Self::POPOVER_SAFETY_INSET * 2.0)
            .max(0.0)
            .min(Self::PROJECT_POPOVER_MAX_WIDTH)
    }

    pub fn project_path_max_chars(rail_width: f32) -> usize {
        let available = (rail_width - Self::PROJECT_ROW_TEXT_HORIZONTAL_RESERVATION).max(0.0);
        (available / Self::UX_TEXT_CHARACTER_ESTIMATE)
            .floor()
            .clamp(
                Self::PROJECT_PATH_MIN_CHARS as f32,
                Self::PATH_DISPLAY_MAX_CHARS as f32,
            ) as usize
    }

    pub fn clamp_project_rail_width_px(width: f32) -> f32 {
        if width.is_finite() {
            width
                .round()
                .clamp(Self::PROJECT_RAIL_WIDTH_MIN, Self::PROJECT_RAIL_WIDTH_MAX)
        } else {
            Self::PROJECT_RAIL_WIDTH_DEFAULT
        }
    }
}

#[derive(Clone, Copy)]
pub struct Typography;

impl Typography {
    pub const DISPLAY: f32 = 24.0;
    pub const TITLE: f32 = 15.0;
    pub const PRIMARY: f32 = 13.0;
    pub const MENU: f32 = 12.0;
    pub const SECONDARY: f32 = 12.0;
    pub const METADATA: f32 = 11.0;
    pub const CODE: f32 = 12.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_insets_reserve_both_edges_before_grid_rounding() {
        assert_eq!(Metrics::content_extent(816.0), 800.0);
        assert_eq!(Metrics::content_extent(416.0), 400.0);
        assert_eq!(Metrics::content_extent(9.0), 0.0);
        assert!(Metrics::CONTENT_PADDING * 2.0 >= Metrics::WORKSPACE_RADIUS);
    }

    #[test]
    fn density_profiles_match_the_accepted_contract() {
        assert_eq!(
            ResolvedMetrics::for_density(UiDensity::Compact),
            ResolvedMetrics {
                dense_row: 24.0,
                control: 28.0,
                panel_padding: 8.0,
                control_gap: 4.0,
            }
        );
        assert_eq!(
            ResolvedMetrics::for_density(UiDensity::Standard).control,
            32.0
        );
        assert_eq!(
            ResolvedMetrics::for_density(UiDensity::Spacious).panel_padding,
            16.0
        );
    }

    #[test]
    fn inspector_mode_icons_match_titlebar_control_geometry() {
        assert_eq!(
            Metrics::INSPECTOR_MODE_WIDTH,
            Metrics::CONTROL * 3.0 + Metrics::EXCLUSIVE_CONTROL_INSET * 2.0
        );
        assert_eq!(Metrics::EXCLUSIVE_CONTROL_INSET, 2.0);
        assert_eq!(
            Metrics::CONTROL - Metrics::EXCLUSIVE_CONTROL_INSET * 2.0,
            28.0
        );
    }

    #[test]
    fn project_rail_auto_hide_delay_is_clamped_to_the_contract() {
        assert_eq!(
            Metrics::clamp_project_rail_auto_hide_delay_ms(0),
            Metrics::PROJECT_RAIL_AUTO_HIDE_MIN_MS
        );
        assert_eq!(
            Metrics::clamp_project_rail_auto_hide_delay_ms(
                Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS
            ),
            Metrics::PROJECT_RAIL_AUTO_HIDE_DEFAULT_MS
        );
        assert_eq!(
            Metrics::clamp_project_rail_auto_hide_delay_ms(u64::MAX),
            Metrics::PROJECT_RAIL_AUTO_HIDE_MAX_MS
        );
    }

    #[test]
    fn inspector_utility_auto_hide_width_is_clamped_to_the_contract() {
        assert_eq!(
            Metrics::clamp_inspector_utility_auto_hide_width_px(0.0),
            Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_MIN
        );
        assert_eq!(
            Metrics::clamp_inspector_utility_auto_hide_width_px(640.0),
            640.0
        );
        assert_eq!(
            Metrics::clamp_inspector_utility_auto_hide_width_px(f32::INFINITY),
            Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_DEFAULT
        );
        assert_eq!(
            Metrics::clamp_inspector_utility_auto_hide_width_px(2_000.0),
            Metrics::INSPECTOR_UTILITY_AUTO_HIDE_WIDTH_MAX
        );
    }

    #[test]
    fn command_palette_visible_rows_are_clamped_to_the_contract() {
        assert_eq!(
            Metrics::clamp_command_palette_visible_rows(0),
            Metrics::COMMAND_PALETTE_VISIBLE_ROWS_MIN
        );
        assert_eq!(
            Metrics::clamp_command_palette_visible_rows(
                Metrics::COMMAND_PALETTE_VISIBLE_ROWS_DEFAULT
            ),
            Metrics::COMMAND_PALETTE_VISIBLE_ROWS_DEFAULT
        );
        assert_eq!(
            Metrics::clamp_command_palette_visible_rows(usize::MAX),
            Metrics::COMMAND_PALETTE_VISIBLE_ROWS_MAX
        );
    }

    #[test]
    fn collapsed_project_controls_have_equal_insets() {
        assert_eq!(Metrics::RAIL_COLLAPSED_INSET, 10.0);
        assert_eq!(
            Metrics::RAIL_COLLAPSED_INSET * 2.0 + Metrics::CONTROL,
            Metrics::RAIL_COLLAPSED
        );
    }

    #[test]
    fn top_chrome_uses_distinct_control_and_group_gaps() {
        assert_eq!(Metrics::CONTROL_INLINE_GAP, 4.0);
        assert_eq!(Metrics::CONTROL_GROUP_GAP, 16.0);
        assert_eq!(Metrics::TOP_CHROME_LEADING_CONTROL_COUNT, 3.0);
        assert_eq!(Metrics::TOP_CHROME_LEADING_ACTIONS, 196.0);
    }

    #[test]
    fn project_rail_width_is_fixed_and_clamped_to_settings_bounds() {
        assert_eq!(
            Metrics::clamp_project_rail_width_px(f32::NAN),
            Metrics::PROJECT_RAIL_WIDTH_DEFAULT
        );
        assert_eq!(
            Metrics::clamp_project_rail_width_px(0.0),
            Metrics::PROJECT_RAIL_WIDTH_MIN
        );
        assert_eq!(Metrics::clamp_project_rail_width_px(287.6), 288.0);
        assert_eq!(
            Metrics::clamp_project_rail_width_px(f32::MAX),
            Metrics::PROJECT_RAIL_WIDTH_MAX
        );
    }

    #[test]
    fn project_popover_width_uses_the_rail_and_window_safety_contract() {
        assert_eq!(
            Metrics::project_popover_width(Metrics::PROJECT_RAIL_WIDTH_MIN),
            224.0
        );
        assert_eq!(
            Metrics::project_popover_width(Metrics::PROJECT_RAIL_WIDTH_DEFAULT),
            Metrics::PROJECT_POPOVER_MAX_WIDTH
        );
        assert_eq!(
            Metrics::project_popover_width(Metrics::PROJECT_RAIL_WIDTH_MAX),
            Metrics::PROJECT_POPOVER_MAX_WIDTH
        );
    }

    #[test]
    fn popover_menu_typography_uses_one_compact_size() {
        assert_eq!(Typography::MENU, 12.0);
    }

    #[test]
    fn project_path_budget_tracks_the_configured_rail_width() {
        assert_eq!(
            Metrics::project_path_max_chars(Metrics::PROJECT_RAIL_WIDTH_MIN),
            26
        );
        assert_eq!(
            Metrics::project_path_max_chars(Metrics::PROJECT_RAIL_WIDTH_DEFAULT),
            33
        );
        assert_eq!(
            Metrics::project_path_max_chars(Metrics::PROJECT_RAIL_WIDTH_MAX),
            Metrics::PATH_DISPLAY_MAX_CHARS
        );
    }

    #[test]
    fn notifications_clear_the_complete_status_bar() {
        assert_eq!(
            Metrics::TOAST_BOTTOM_INSET,
            Metrics::STATUS + Metrics::SPACE_4
        );
    }
}
