use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

/// Font style of a TextMate rule (`fontStyle`, space separated).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TokenFontStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

impl TokenFontStyle {
    pub fn parse(value: &str) -> Result<Self, String> {
        let mut style = Self::default();
        for word in value.split_whitespace() {
            match word {
                "bold" => style.bold = true,
                "italic" => style.italic = true,
                "underline" => style.underline = true,
                "strikethrough" => style.strikethrough = true,
                other => return Err(format!("unknown fontStyle {other:?}")),
            }
        }
        Ok(style)
    }
}

/// One TextMate `tokenColors` rule, verbatim from the export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenRule {
    pub name: String,
    /// Scope selectors, each possibly a space-separated descendant selector.
    pub scopes: Vec<String>,
    pub foreground: Option<Rgba>,
    /// `None` when the rule does not set `fontStyle` (it inherits).
    pub font_style: Option<TokenFontStyle>,
}

#[cfg(feature = "ultra-themes")]
mod ultra;
#[cfg(feature = "ultra-themes")]
pub use ultra::{
    ROLE_MAP, Recipe, ULTRA_DESIGN_TOKENS_VERSION, ULTRA_HUES, ULTRA_ROLES, UltraPalette,
    UltraTokens, recipe_for,
};

/// A theme's TextMate scope rules. Ultra themes carry their exported
/// `tokenColors`; the code editor colours each token by its scope stack and
/// falls back to [`SyntaxPalette`] categories only for themes without rules.
///
/// Equality is identity: the rules are static per palette, so two handles are
/// equal exactly when they come from the same palette.
#[derive(Clone, Copy, Debug)]
pub struct SyntaxRules(&'static [TokenRule]);

impl SyntaxRules {
    pub fn new(rules: &'static [TokenRule]) -> Self {
        Self(rules)
    }

    pub fn rules(self) -> &'static [TokenRule] {
        self.0
    }

    /// Stable identity for caching anything derived from these rules.
    pub fn id(self) -> usize {
        self.0.as_ptr() as usize
    }
}

impl PartialEq for SyntaxRules {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

impl Eq for SyntaxRules {}

pub const THEME_SCHEMA_VERSION: u32 = 2;
#[cfg(not(feature = "ultra-themes"))]
pub const DEFAULT_THEME_NAME: &str = "Catppuccin Mocha";
#[cfg(feature = "ultra-themes")]
pub const DEFAULT_THEME_NAME: &str = "Ultra Dusk";

/// Reserved even in source builds so switching builds cannot shadow a built-in.
pub fn is_ultra_theme(name: &str) -> bool {
    matches!(name, "Ultra Dusk" | "Ultra Vivid" | "Ultra Broadcast")
}

const fn legacy_schema_version() -> u32 {
    1
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WorkbenchThemeSpec {
    pub surface_base: Option<String>,
    pub surface_chrome: Option<String>,
    pub surface_panel: Option<String>,
    pub surface_raised: Option<String>,
    pub surface_selected: Option<String>,
    pub surface_hover: Option<String>,
    pub border_subtle: Option<String>,
    pub border_strong: Option<String>,
    pub text_primary: Option<String>,
    pub text_secondary: Option<String>,
    pub text_muted: Option<String>,
    pub accent_primary: Option<String>,
    pub accent_success: Option<String>,
    pub accent_warning: Option<String>,
    pub accent_danger: Option<String>,
    pub accent_info: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EditorThemeSpec {
    pub background: Option<String>,
    pub foreground: Option<String>,
    pub muted: Option<String>,
    pub caret: Option<String>,
    pub selection: Option<String>,
    pub current_line: Option<String>,
    pub search_match: Option<String>,
    pub current_search_match: Option<String>,
    pub gutter_background: Option<String>,
    pub gutter_foreground: Option<String>,
    pub gutter_separator: Option<String>,
    pub scrollbar_track: Option<String>,
    pub scrollbar_thumb: Option<String>,
    pub scrollbar_thumb_hover: Option<String>,
    pub active_tab_background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_focused: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gutter_background_focused: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ime_preedit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markup_heading: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markup_bold: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markup_italic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markup_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markup_list: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markup_quote: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChromeThemeSpec {
    pub titlebar_background: Option<String>,
    pub sidebar_background: Option<String>,
    pub panel_background: Option<String>,
    pub panel_border: Option<String>,
    pub pane_background: Option<String>,
    pub pane_focused_background: Option<String>,
    pub pane_border: Option<String>,
    pub scrim: Option<String>,
    pub drawer_background: Option<String>,
    pub drawer_foreground: Option<String>,
    pub drawer_border: Option<String>,
    pub popover_background: Option<String>,
    pub popover_foreground: Option<String>,
    pub popover_border: Option<String>,
    pub divider: Option<String>,
    pub divider_hover: Option<String>,
    pub divider_active: Option<String>,
    pub tab_active_background: Option<String>,
    pub tab_active_foreground: Option<String>,
    pub tab_active_border: Option<String>,
    pub tab_inactive_background: Option<String>,
    pub tab_inactive_foreground: Option<String>,
    pub tab_hover_background: Option<String>,
    pub tab_pressed_background: Option<String>,
    pub tab_drop_indicator: Option<String>,
    pub tab_drag_preview_background: Option<String>,
    pub tab_drag_preview_border: Option<String>,
    pub status_background: Option<String>,
    pub status_foreground: Option<String>,
    pub status_border: Option<String>,
    pub status_item_hover_background: Option<String>,
    pub status_item_hover_foreground: Option<String>,
    pub status_mode_background: Option<String>,
    pub status_mode_foreground: Option<String>,
    pub status_mode_border: Option<String>,
    pub menu_background: Option<String>,
    pub menu_foreground: Option<String>,
    pub menu_border: Option<String>,
    pub menu_hover_background: Option<String>,
    pub dialog_background: Option<String>,
    pub dialog_foreground: Option<String>,
    pub dialog_border: Option<String>,
    pub tooltip_background: Option<String>,
    pub tooltip_foreground: Option<String>,
    pub tooltip_border: Option<String>,
    pub toast_background: Option<String>,
    pub toast_foreground: Option<String>,
    pub toast_border: Option<String>,
    pub scrollbar_track: Option<String>,
    pub scrollbar_thumb: Option<String>,
    pub scrollbar_thumb_hover: Option<String>,
    pub scrollbar_thumb_active: Option<String>,
    pub shadow_drawer: Option<String>,
    pub shadow_popover: Option<String>,
    pub shadow_dialog: Option<String>,
    pub shadow_toast: Option<String>,
    pub shadow_tooltip: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ControlThemeSpec {
    pub input_background: Option<String>,
    pub input_foreground: Option<String>,
    pub input_placeholder: Option<String>,
    pub input_border: Option<String>,
    pub input_border_hover: Option<String>,
    pub input_border_focused: Option<String>,
    pub button_background: Option<String>,
    pub button_foreground: Option<String>,
    pub button_border: Option<String>,
    pub button_hover_background: Option<String>,
    pub button_hover_border: Option<String>,
    pub button_pressed_background: Option<String>,
    pub button_pressed_border: Option<String>,
    pub button_primary_background: Option<String>,
    pub button_primary_foreground: Option<String>,
    pub button_primary_border: Option<String>,
    pub button_primary_hover_background: Option<String>,
    pub button_primary_hover_foreground: Option<String>,
    pub button_primary_hover_border: Option<String>,
    pub button_primary_pressed_background: Option<String>,
    pub button_primary_pressed_foreground: Option<String>,
    pub button_primary_pressed_border: Option<String>,
    pub button_danger_background: Option<String>,
    pub button_danger_foreground: Option<String>,
    pub button_danger_border: Option<String>,
    pub button_danger_hover_background: Option<String>,
    pub button_danger_hover_foreground: Option<String>,
    pub button_danger_hover_border: Option<String>,
    pub button_danger_pressed_background: Option<String>,
    pub button_danger_pressed_foreground: Option<String>,
    pub button_danger_pressed_border: Option<String>,
    pub button_selected_background: Option<String>,
    pub button_selected_foreground: Option<String>,
    pub button_selected_border: Option<String>,
    pub button_selected_hover_background: Option<String>,
    pub button_selected_hover_foreground: Option<String>,
    pub button_selected_hover_border: Option<String>,
    pub button_selected_pressed_background: Option<String>,
    pub button_selected_pressed_foreground: Option<String>,
    pub button_selected_pressed_border: Option<String>,
    pub disabled_background: Option<String>,
    pub disabled_foreground: Option<String>,
    pub disabled_border: Option<String>,
    pub segmented_track_background: Option<String>,
    pub segmented_track_border: Option<String>,
    pub segmented_inactive_foreground: Option<String>,
    pub segmented_active_background: Option<String>,
    pub segmented_active_foreground: Option<String>,
    pub segmented_active_border: Option<String>,
    pub segmented_active_hover_background: Option<String>,
    pub segmented_active_hover_foreground: Option<String>,
    pub segmented_active_hover_border: Option<String>,
    pub segmented_active_pressed_background: Option<String>,
    pub segmented_active_pressed_foreground: Option<String>,
    pub segmented_active_pressed_border: Option<String>,
    pub checkbox_background: Option<String>,
    pub checkbox_border: Option<String>,
    pub checkbox_checked_background: Option<String>,
    pub checkbox_checked_foreground: Option<String>,
    pub checkbox_checked_border: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StateThemeSpec {
    pub hover: Option<String>,
    pub active: Option<String>,
    pub selected: Option<String>,
    pub on_hover: Option<String>,
    pub on_active: Option<String>,
    pub on_selected: Option<String>,
    pub border_default: Option<String>,
    pub border_strong: Option<String>,
    pub focus_ring: Option<String>,
    pub focus_halo: Option<String>,
    pub disabled_foreground: Option<String>,
    pub disabled_background: Option<String>,
    pub disabled_border: Option<String>,
    pub link: Option<String>,
    pub link_hover: Option<String>,
    pub text_selection: Option<String>,
    pub text_on_selection: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DiagnosticThemeSpec {
    pub error_foreground: Option<String>,
    pub error_background: Option<String>,
    pub warning_foreground: Option<String>,
    pub warning_background: Option<String>,
    pub info_foreground: Option<String>,
    pub info_background: Option<String>,
    pub hint_foreground: Option<String>,
    pub hint_background: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VcsThemeSpec {
    pub added_foreground: Option<String>,
    pub added_background: Option<String>,
    pub added_gutter: Option<String>,
    pub removed_foreground: Option<String>,
    pub removed_background: Option<String>,
    pub removed_gutter: Option<String>,
    pub modified_foreground: Option<String>,
    pub modified_background: Option<String>,
    pub modified_gutter: Option<String>,
    pub conflict_foreground: Option<String>,
    pub conflict_background: Option<String>,
    pub conflict_gutter: Option<String>,
    pub staged: Option<String>,
    pub untracked: Option<String>,
    pub ignored: Option<String>,
    pub renamed: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AgentThemeSpec {
    pub thinking_background: Option<String>,
    pub thinking_border: Option<String>,
    pub thinking_foreground: Option<String>,
    pub thinking_label: Option<String>,
    pub user_background: Option<String>,
    pub user_foreground: Option<String>,
    pub assistant_foreground: Option<String>,
    pub assistant_label: Option<String>,
    pub tool_background: Option<String>,
    pub tool_border: Option<String>,
    pub tool_name: Option<String>,
    pub tool_result: Option<String>,
    pub gate_background: Option<String>,
    pub gate_border: Option<String>,
    pub gate_label: Option<String>,
    pub plan_done: Option<String>,
    pub plan_active: Option<String>,
    pub plan_blocked: Option<String>,
    pub plan_queued: Option<String>,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub fn blend(self, overlay: Self, amount: f32) -> Self {
        let t = amount.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| ((a as f32) * (1.0 - t) + (b as f32) * t).round() as u8;
        Self::rgb(
            mix(self.r, overlay.r),
            mix(self.g, overlay.g),
            mix(self.b, overlay.b),
        )
    }

    pub const fn with_alpha(self, alpha: u8) -> Self {
        Self { a: alpha, ..self }
    }

    pub fn luminance(self) -> f32 {
        0.299 * self.r as f32 + 0.587 * self.g as f32 + 0.114 * self.b as f32
    }

    pub fn hex_rgb(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThemeSpec {
    #[serde(default = "legacy_schema_version")]
    pub schema_version: u32,
    pub name: String,
    pub background: String,
    pub foreground: String,
    pub cursor: String,
    pub selection: String,
    pub ansi: [String; 8],
    pub brights: [String; 8],
    /// Terminal ground while its pane has focus. Derived from `background`
    /// when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_focused: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syntax_keyword: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syntax_string: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syntax_comment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syntax_function: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syntax_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syntax_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syntax_punctuation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workbench: Option<WorkbenchThemeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor: Option<EditorThemeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome: Option<ChromeThemeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<ControlThemeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<StateThemeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<DiagnosticThemeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vcs: Option<VcsThemeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentThemeSpec>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedTheme {
    pub background: Rgba,
    pub background_focused: Rgba,
    pub foreground: Rgba,
    pub cursor: Rgba,
    pub selection: Rgba,
    pub ansi: [Rgba; 8],
    pub brights: [Rgba; 8],
    pub syntax_keyword: Option<Rgba>,
    pub syntax_string: Option<Rgba>,
    pub syntax_comment: Option<Rgba>,
    pub syntax_function: Option<Rgba>,
    pub syntax_type: Option<Rgba>,
    pub syntax_number: Option<Rgba>,
    pub syntax_punctuation: Option<Rgba>,
    /// Lightest and darkest opaque colours this theme paints. Any contrast
    /// repair moves toward one of these, never toward an outside colour.
    pub contrast_light: Rgba,
    pub contrast_dark: Rgba,
    pub workbench: WorkbenchPalette,
    pub editor: EditorPalette,
    pub chrome: ChromePalette,
    pub controls: ControlPalette,
    pub state: StatePalette,
    pub diagnostics: DiagnosticPalette,
    pub vcs: VcsPalette,
    pub agent: AgentPalette,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalPalette {
    pub background: Rgba,
    pub background_focused: Rgba,
    pub foreground: Rgba,
    pub cursor: Rgba,
    pub selection: Rgba,
    pub ansi: [Rgba; 8],
    pub brights: [Rgba; 8],
    pub contrast_light: Rgba,
    pub contrast_dark: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkbenchPalette {
    pub surface_base: Rgba,
    pub surface_chrome: Rgba,
    pub surface_panel: Rgba,
    pub surface_raised: Rgba,
    pub surface_selected: Rgba,
    pub surface_hover: Rgba,
    pub border_subtle: Rgba,
    pub border_strong: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent_primary: Rgba,
    pub accent_success: Rgba,
    pub accent_warning: Rgba,
    pub accent_danger: Rgba,
    pub accent_info: Rgba,
    pub tab_active_bg: Rgba,
    pub tab_inactive_bg: Rgba,
    pub tab_inactive_text: Rgba,
    pub status_bg: Rgba,
    pub toast_bg: Rgba,
    pub toast_text: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxPalette {
    pub plain: Rgba,
    pub keyword: Rgba,
    pub string: Rgba,
    pub comment: Rgba,
    pub function: Rgba,
    pub r#type: Rgba,
    pub number: Rgba,
    pub punctuation: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditorPalette {
    pub background: Rgba,
    pub background_focused: Rgba,
    pub foreground: Rgba,
    pub muted: Rgba,
    pub caret: Rgba,
    pub selection: Rgba,
    pub current_line: Rgba,
    pub search_match: Rgba,
    pub current_search_match: Rgba,
    pub gutter_background: Rgba,
    pub gutter_foreground: Rgba,
    pub gutter_separator: Rgba,
    pub scrollbar_track: Rgba,
    pub scrollbar_thumb: Rgba,
    pub scrollbar_thumb_hover: Rgba,
    pub active_tab_background: Rgba,
    pub gutter_background_focused: Rgba,
    pub ime_preedit: Rgba,
    pub syntax: SyntaxPalette,
    /// Scope rules that take precedence over `syntax` when present.
    pub syntax_rules: Option<SyntaxRules>,
    pub markup_heading: Rgba,
    pub markup_bold: Rgba,
    pub markup_italic: Rgba,
    pub markup_code: Rgba,
    pub markup_list: Rgba,
    pub markup_quote: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChromePalette {
    pub titlebar_background: Rgba,
    pub sidebar_background: Rgba,
    pub panel_background: Rgba,
    pub panel_border: Rgba,
    pub pane_background: Rgba,
    pub pane_focused_background: Rgba,
    pub pane_border: Rgba,
    pub scrim: Rgba,
    pub drawer_background: Rgba,
    pub drawer_foreground: Rgba,
    pub drawer_border: Rgba,
    pub popover_background: Rgba,
    pub popover_foreground: Rgba,
    pub popover_border: Rgba,
    pub divider: Rgba,
    pub divider_hover: Rgba,
    pub divider_active: Rgba,
    pub tab_active_background: Rgba,
    pub tab_active_foreground: Rgba,
    pub tab_active_border: Rgba,
    pub tab_inactive_background: Rgba,
    pub tab_inactive_foreground: Rgba,
    pub tab_hover_background: Rgba,
    pub tab_pressed_background: Rgba,
    pub tab_drop_indicator: Rgba,
    pub tab_drag_preview_background: Rgba,
    pub tab_drag_preview_border: Rgba,
    pub status_background: Rgba,
    pub status_foreground: Rgba,
    pub status_border: Rgba,
    pub status_item_hover_background: Rgba,
    pub status_item_hover_foreground: Rgba,
    pub status_mode_background: Rgba,
    pub status_mode_foreground: Rgba,
    pub status_mode_border: Rgba,
    pub menu_background: Rgba,
    pub menu_foreground: Rgba,
    pub menu_border: Rgba,
    pub menu_hover_background: Rgba,
    pub dialog_background: Rgba,
    pub dialog_foreground: Rgba,
    pub dialog_border: Rgba,
    pub tooltip_background: Rgba,
    pub tooltip_foreground: Rgba,
    pub tooltip_border: Rgba,
    pub toast_background: Rgba,
    pub toast_foreground: Rgba,
    pub toast_border: Rgba,
    pub scrollbar_track: Rgba,
    pub scrollbar_thumb: Rgba,
    pub scrollbar_thumb_hover: Rgba,
    pub scrollbar_thumb_active: Rgba,
    pub shadow_drawer: Rgba,
    pub shadow_popover: Rgba,
    pub shadow_dialog: Rgba,
    pub shadow_toast: Rgba,
    pub shadow_tooltip: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlPalette {
    pub input_background: Rgba,
    pub input_foreground: Rgba,
    pub input_placeholder: Rgba,
    pub input_border: Rgba,
    pub input_border_hover: Rgba,
    pub input_border_focused: Rgba,
    pub button_background: Rgba,
    pub button_foreground: Rgba,
    pub button_border: Rgba,
    pub button_hover_background: Rgba,
    pub button_hover_border: Rgba,
    pub button_pressed_background: Rgba,
    pub button_pressed_border: Rgba,
    pub button_primary_background: Rgba,
    pub button_primary_foreground: Rgba,
    pub button_primary_border: Rgba,
    pub button_primary_hover_background: Rgba,
    pub button_primary_hover_foreground: Rgba,
    pub button_primary_hover_border: Rgba,
    pub button_primary_pressed_background: Rgba,
    pub button_primary_pressed_foreground: Rgba,
    pub button_primary_pressed_border: Rgba,
    pub button_danger_background: Rgba,
    pub button_danger_foreground: Rgba,
    pub button_danger_border: Rgba,
    pub button_danger_hover_background: Rgba,
    pub button_danger_hover_foreground: Rgba,
    pub button_danger_hover_border: Rgba,
    pub button_danger_pressed_background: Rgba,
    pub button_danger_pressed_foreground: Rgba,
    pub button_danger_pressed_border: Rgba,
    pub button_selected_background: Rgba,
    pub button_selected_foreground: Rgba,
    pub button_selected_border: Rgba,
    pub button_selected_hover_background: Rgba,
    pub button_selected_hover_foreground: Rgba,
    pub button_selected_hover_border: Rgba,
    pub button_selected_pressed_background: Rgba,
    pub button_selected_pressed_foreground: Rgba,
    pub button_selected_pressed_border: Rgba,
    pub disabled_background: Rgba,
    pub disabled_foreground: Rgba,
    pub disabled_border: Rgba,
    pub segmented_track_background: Rgba,
    pub segmented_track_border: Rgba,
    pub segmented_inactive_foreground: Rgba,
    pub segmented_active_background: Rgba,
    pub segmented_active_foreground: Rgba,
    pub segmented_active_border: Rgba,
    pub segmented_active_hover_background: Rgba,
    pub segmented_active_hover_foreground: Rgba,
    pub segmented_active_hover_border: Rgba,
    pub segmented_active_pressed_background: Rgba,
    pub segmented_active_pressed_foreground: Rgba,
    pub segmented_active_pressed_border: Rgba,
    pub checkbox_background: Rgba,
    pub checkbox_border: Rgba,
    pub checkbox_checked_background: Rgba,
    pub checkbox_checked_foreground: Rgba,
    pub checkbox_checked_border: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatePalette {
    pub hover: Rgba,
    pub active: Rgba,
    pub selected: Rgba,
    pub on_hover: Rgba,
    pub on_active: Rgba,
    pub on_selected: Rgba,
    pub border_default: Rgba,
    pub border_strong: Rgba,
    pub focus_ring: Rgba,
    pub focus_halo: Rgba,
    pub disabled_foreground: Rgba,
    pub disabled_background: Rgba,
    pub disabled_border: Rgba,
    pub link: Rgba,
    pub link_hover: Rgba,
    pub text_selection: Rgba,
    pub text_on_selection: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiagnosticPalette {
    pub error_foreground: Rgba,
    pub error_background: Rgba,
    pub warning_foreground: Rgba,
    pub warning_background: Rgba,
    pub info_foreground: Rgba,
    pub info_background: Rgba,
    pub hint_foreground: Rgba,
    pub hint_background: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VcsPalette {
    pub added_foreground: Rgba,
    pub added_background: Rgba,
    pub added_gutter: Rgba,
    pub removed_foreground: Rgba,
    pub removed_background: Rgba,
    pub removed_gutter: Rgba,
    pub modified_foreground: Rgba,
    pub modified_background: Rgba,
    pub modified_gutter: Rgba,
    pub conflict_foreground: Rgba,
    pub conflict_background: Rgba,
    pub conflict_gutter: Rgba,
    pub staged: Rgba,
    pub untracked: Rgba,
    pub ignored: Rgba,
    pub renamed: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentPalette {
    pub thinking_background: Rgba,
    pub thinking_border: Rgba,
    pub thinking_foreground: Rgba,
    pub thinking_label: Rgba,
    pub user_background: Rgba,
    pub user_foreground: Rgba,
    pub assistant_foreground: Rgba,
    pub assistant_label: Rgba,
    pub tool_background: Rgba,
    pub tool_border: Rgba,
    pub tool_name: Rgba,
    pub tool_result: Rgba,
    pub gate_background: Rgba,
    pub gate_border: Rgba,
    pub gate_label: Rgba,
    pub plan_done: Rgba,
    pub plan_active: Rgba,
    pub plan_blocked: Rgba,
    pub plan_queued: Rgba,
}

#[derive(Clone, Copy)]
struct CoreTheme {
    background: Rgba,
    background_focused: Option<Rgba>,
    foreground: Rgba,
    cursor: Rgba,
    selection: Rgba,
    ansi: [Rgba; 8],
    brights: [Rgba; 8],
    syntax_keyword: Option<Rgba>,
    syntax_string: Option<Rgba>,
    syntax_comment: Option<Rgba>,
    syntax_function: Option<Rgba>,
    syntax_type: Option<Rgba>,
    syntax_number: Option<Rgba>,
    syntax_punctuation: Option<Rgba>,
    light: Rgba,
    dark: Rgba,
}

impl CoreTheme {
    /// The structural ink that reads against the background: the theme's own
    /// lightest colour on a dark ground, its darkest on a light one.
    fn structural(self) -> Rgba {
        if self.background.luminance() < 128.0 {
            self.light
        } else {
            self.dark
        }
    }
}

/// WCAG relative luminance.
pub fn relative_luminance(color: Rgba) -> f32 {
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

/// WCAG contrast ratio, ignoring alpha.
pub fn contrast_ratio(left: Rgba, right: Rgba) -> f32 {
    let left = relative_luminance(left);
    let right = relative_luminance(right);
    (left.max(right) + 0.05) / (left.min(right) + 0.05)
}

fn extremes(colors: impl IntoIterator<Item = Rgba>) -> Option<(Rgba, Rgba)> {
    colors
        .into_iter()
        .filter(|color| color.a == u8::MAX)
        .fold(None, |acc, color| match acc {
            None => Some((color, color)),
            Some((light, dark)) => Some((
                if relative_luminance(color) > relative_luminance(light) {
                    color
                } else {
                    light
                },
                if relative_luminance(color) < relative_luminance(dark) {
                    color
                } else {
                    dark
                },
            )),
        })
}

macro_rules! color_spec {
    ($palette:expr, $spec:ident, [$($field:ident),* $(,)?]) => {
        $spec {
            $($field: Some($palette.$field.hex_rgb()),)*
        }
    };
}

impl ThemeSpec {
    pub fn validate(&self) -> Result<(), ThemeError> {
        if !(1..=THEME_SCHEMA_VERSION).contains(&self.schema_version) {
            return Err(ThemeError::Validation(format!(
                "unsupported theme schema version: {}",
                self.schema_version
            )));
        }
        if self.name.trim().is_empty() {
            return Err(ThemeError::Validation("theme name cannot be empty".into()));
        }
        for (label, value) in [
            ("background", self.background.as_str()),
            ("foreground", self.foreground.as_str()),
            ("cursor", self.cursor.as_str()),
            ("selection", self.selection.as_str()),
        ] {
            validate_color(label, value)?;
        }
        for (index, value) in self.ansi.iter().enumerate() {
            validate_color(&format!("ansi[{index}]"), value)?;
        }
        for (index, value) in self.brights.iter().enumerate() {
            validate_color(&format!("brights[{index}]"), value)?;
        }
        if let Some(value) = &self.background_focused {
            validate_color("background_focused", value)?;
        }
        for (group, value) in [
            ("workbench", serde_json::to_value(&self.workbench)?),
            ("editor", serde_json::to_value(&self.editor)?),
            ("chrome", serde_json::to_value(&self.chrome)?),
            ("controls", serde_json::to_value(&self.controls)?),
            ("state", serde_json::to_value(&self.state)?),
            ("diagnostics", serde_json::to_value(&self.diagnostics)?),
            ("vcs", serde_json::to_value(&self.vcs)?),
            ("agent", serde_json::to_value(&self.agent)?),
        ] {
            validate_color_value(group, &value)?;
        }
        Ok(())
    }

    pub fn resolve(&self) -> ResolvedTheme {
        let color = |value: &str| parse_hex_color(value).unwrap_or(Rgba::WHITE);
        let optional = |value: &Option<String>| value.as_deref().and_then(parse_hex_color);
        let background = color(&self.background);
        let foreground = color(&self.foreground);
        let cursor = color(&self.cursor);
        let selection = color(&self.selection);
        let ansi: [Rgba; 8] = std::array::from_fn(|index| color(&self.ansi[index]));
        let brights: [Rgba; 8] = std::array::from_fn(|index| color(&self.brights[index]));
        let (light, dark) = extremes(
            [background, foreground, cursor, selection]
                .into_iter()
                .chain(ansi)
                .chain(brights),
        )
        .unwrap_or((foreground, background));
        let core = CoreTheme {
            background,
            background_focused: optional(&self.background_focused),
            foreground,
            cursor,
            selection,
            ansi,
            brights,
            syntax_keyword: optional(&self.syntax_keyword),
            syntax_string: optional(&self.syntax_string),
            syntax_comment: optional(&self.syntax_comment),
            syntax_function: optional(&self.syntax_function),
            syntax_type: optional(&self.syntax_type),
            syntax_number: optional(&self.syntax_number),
            syntax_punctuation: optional(&self.syntax_punctuation),
            light,
            dark,
        };
        let mut workbench = derived_workbench_palette(core);
        apply_workbench_overrides(&mut workbench, self.workbench.as_ref());
        let mut editor = derived_editor_palette(core, workbench);
        apply_editor_overrides(&mut editor, self.editor.as_ref());
        // Built-in names cannot be reused by imports, so the name identifies
        // an Ultra theme and its exported scope rules.
        #[cfg(feature = "ultra-themes")]
        {
            editor.syntax_rules =
                UltraPalette::from_theme_name(&self.name).map(UltraPalette::syntax_rules);
        }
        let mut chrome = derived_chrome_palette(workbench, core);
        apply_chrome_overrides(&mut chrome, self.chrome.as_ref());
        workbench.tab_active_bg = chrome.tab_active_background;
        workbench.tab_inactive_bg = chrome.tab_inactive_background;
        workbench.tab_inactive_text = chrome.tab_inactive_foreground;
        workbench.status_bg = chrome.status_background;
        workbench.toast_bg = chrome.toast_background;
        workbench.toast_text = chrome.toast_foreground;
        let mut controls = derived_control_palette(workbench, core);
        apply_control_overrides(&mut controls, self.controls.as_ref());
        let mut state = derived_state_palette(workbench);
        apply_state_overrides(&mut state, self.state.as_ref());
        let mut diagnostics = derived_diagnostic_palette(workbench);
        apply_diagnostic_overrides(&mut diagnostics, self.diagnostics.as_ref());
        let mut vcs = derived_vcs_palette(workbench);
        apply_vcs_overrides(&mut vcs, self.vcs.as_ref());
        let mut agent = derived_agent_palette(workbench);
        apply_agent_overrides(&mut agent, self.agent.as_ref());
        let mut resolved = ResolvedTheme {
            background: core.background,
            background_focused: core
                .background_focused
                .unwrap_or_else(|| core.background.blend(workbench.text_primary, 0.04)),
            foreground: core.foreground,
            cursor: core.cursor,
            selection: core.selection,
            ansi: core.ansi,
            brights: core.brights,
            syntax_keyword: core.syntax_keyword,
            syntax_string: core.syntax_string,
            syntax_comment: core.syntax_comment,
            syntax_function: core.syntax_function,
            syntax_type: core.syntax_type,
            syntax_number: core.syntax_number,
            syntax_punctuation: core.syntax_punctuation,
            contrast_light: core.light,
            contrast_dark: core.dark,
            workbench,
            editor,
            chrome,
            controls,
            state,
            diagnostics,
            vcs,
            agent,
        };
        if let Some((light, dark)) =
            extremes(resolved.named_colors().into_iter().map(|(_, color)| color))
        {
            resolved.contrast_light = light;
            resolved.contrast_dark = dark;
        }
        resolved
    }

    pub fn normalized(&self) -> Self {
        let resolved = self.resolve();
        let mut normalized = self.clone();
        normalized.schema_version = THEME_SCHEMA_VERSION;
        normalized.background_focused = Some(resolved.background_focused.hex_rgb());
        fill_resolved_roles(&mut normalized, &resolved);
        normalized
    }

    fn with_syntax(mut self, values: [&str; 7]) -> Self {
        self.syntax_keyword = Some(values[0].into());
        self.syntax_string = Some(values[1].into());
        self.syntax_comment = Some(values[2].into());
        self.syntax_function = Some(values[3].into());
        self.syntax_type = Some(values[4].into());
        self.syntax_number = Some(values[5].into());
        self.syntax_punctuation = Some(values[6].into());
        self
    }
}

/// Writes every resolved role group into `normalized` as authored values.
fn fill_resolved_roles(normalized: &mut ThemeSpec, resolved: &ResolvedTheme) {
    normalized.workbench = Some(color_spec!(
        resolved.workbench,
        WorkbenchThemeSpec,
        [
            surface_base,
            surface_chrome,
            surface_panel,
            surface_raised,
            surface_selected,
            surface_hover,
            border_subtle,
            border_strong,
            text_primary,
            text_secondary,
            text_muted,
            accent_primary,
            accent_success,
            accent_warning,
            accent_danger,
            accent_info,
        ]
    ));
    normalized.editor = Some(color_spec!(
        resolved.editor,
        EditorThemeSpec,
        [
            background,
            foreground,
            muted,
            caret,
            selection,
            current_line,
            search_match,
            current_search_match,
            gutter_background,
            gutter_foreground,
            gutter_separator,
            scrollbar_track,
            scrollbar_thumb,
            scrollbar_thumb_hover,
            active_tab_background,
            background_focused,
            gutter_background_focused,
            ime_preedit,
            markup_heading,
            markup_bold,
            markup_italic,
            markup_code,
            markup_list,
            markup_quote,
        ]
    ));
    normalized.chrome = Some(color_spec!(
        resolved.chrome,
        ChromeThemeSpec,
        [
            titlebar_background,
            sidebar_background,
            panel_background,
            panel_border,
            pane_background,
            pane_focused_background,
            pane_border,
            scrim,
            drawer_background,
            drawer_foreground,
            drawer_border,
            popover_background,
            popover_foreground,
            popover_border,
            divider,
            divider_hover,
            divider_active,
            tab_active_background,
            tab_active_foreground,
            tab_active_border,
            tab_inactive_background,
            tab_inactive_foreground,
            tab_hover_background,
            tab_pressed_background,
            tab_drop_indicator,
            tab_drag_preview_background,
            tab_drag_preview_border,
            status_background,
            status_foreground,
            status_border,
            status_item_hover_background,
            status_item_hover_foreground,
            status_mode_background,
            status_mode_foreground,
            status_mode_border,
            menu_background,
            menu_foreground,
            menu_border,
            menu_hover_background,
            dialog_background,
            dialog_foreground,
            dialog_border,
            tooltip_background,
            tooltip_foreground,
            tooltip_border,
            toast_background,
            toast_foreground,
            toast_border,
            scrollbar_track,
            scrollbar_thumb,
            scrollbar_thumb_hover,
            scrollbar_thumb_active,
            shadow_drawer,
            shadow_popover,
            shadow_dialog,
            shadow_toast,
            shadow_tooltip,
        ]
    ));
    normalized.controls = Some(color_spec!(
        resolved.controls,
        ControlThemeSpec,
        [
            input_background,
            input_foreground,
            input_placeholder,
            input_border,
            input_border_hover,
            input_border_focused,
            button_background,
            button_foreground,
            button_border,
            button_hover_background,
            button_hover_border,
            button_pressed_background,
            button_pressed_border,
            button_primary_background,
            button_primary_foreground,
            button_primary_border,
            button_primary_hover_background,
            button_primary_hover_foreground,
            button_primary_hover_border,
            button_primary_pressed_background,
            button_primary_pressed_foreground,
            button_primary_pressed_border,
            button_danger_background,
            button_danger_foreground,
            button_danger_border,
            button_danger_hover_background,
            button_danger_hover_foreground,
            button_danger_hover_border,
            button_danger_pressed_background,
            button_danger_pressed_foreground,
            button_danger_pressed_border,
            button_selected_background,
            button_selected_foreground,
            button_selected_border,
            button_selected_hover_background,
            button_selected_hover_foreground,
            button_selected_hover_border,
            button_selected_pressed_background,
            button_selected_pressed_foreground,
            button_selected_pressed_border,
            disabled_background,
            disabled_foreground,
            disabled_border,
            segmented_track_background,
            segmented_track_border,
            segmented_inactive_foreground,
            segmented_active_background,
            segmented_active_foreground,
            segmented_active_border,
            segmented_active_hover_background,
            segmented_active_hover_foreground,
            segmented_active_hover_border,
            segmented_active_pressed_background,
            segmented_active_pressed_foreground,
            segmented_active_pressed_border,
            checkbox_background,
            checkbox_border,
            checkbox_checked_background,
            checkbox_checked_foreground,
            checkbox_checked_border,
        ]
    ));
    normalized.state = Some(color_spec!(
        resolved.state,
        StateThemeSpec,
        [
            hover,
            active,
            selected,
            on_hover,
            on_active,
            on_selected,
            border_default,
            border_strong,
            focus_ring,
            focus_halo,
            disabled_foreground,
            disabled_background,
            disabled_border,
            link,
            link_hover,
            text_selection,
            text_on_selection,
        ]
    ));
    normalized.diagnostics = Some(color_spec!(
        resolved.diagnostics,
        DiagnosticThemeSpec,
        [
            error_foreground,
            error_background,
            warning_foreground,
            warning_background,
            info_foreground,
            info_background,
            hint_foreground,
            hint_background,
        ]
    ));
    normalized.vcs = Some(color_spec!(
        resolved.vcs,
        VcsThemeSpec,
        [
            added_foreground,
            added_background,
            added_gutter,
            removed_foreground,
            removed_background,
            removed_gutter,
            modified_foreground,
            modified_background,
            modified_gutter,
            conflict_foreground,
            conflict_background,
            conflict_gutter,
            staged,
            untracked,
            ignored,
            renamed,
        ]
    ));
    normalized.agent = Some(color_spec!(
        resolved.agent,
        AgentThemeSpec,
        [
            thinking_background,
            thinking_border,
            thinking_foreground,
            thinking_label,
            user_background,
            user_foreground,
            assistant_foreground,
            assistant_label,
            tool_background,
            tool_border,
            tool_name,
            tool_result,
            gate_background,
            gate_border,
            gate_label,
            plan_done,
            plan_active,
            plan_blocked,
            plan_queued,
        ]
    ));
}

impl ResolvedTheme {
    pub fn terminal_palette(self) -> TerminalPalette {
        TerminalPalette {
            background: self.background,
            background_focused: self.background_focused,
            foreground: self.foreground,
            cursor: self.cursor,
            selection: self.selection,
            ansi: self.ansi,
            brights: self.brights,
            contrast_light: self.contrast_light,
            contrast_dark: self.contrast_dark,
        }
    }

    /// Every colour this theme can paint, keyed by its role path (the same
    /// paths as [`ROLE_MAP`]). Duplicated mirrors (`workbench.tab_*`,
    /// `editor.syntax.*`) are included so callers can check any field.
    pub fn named_colors(&self) -> Vec<(String, Rgba)> {
        let mut spec = ThemeSpec {
            schema_version: THEME_SCHEMA_VERSION,
            name: String::new(),
            background: self.background.hex_rgb(),
            foreground: self.foreground.hex_rgb(),
            cursor: self.cursor.hex_rgb(),
            selection: self.selection.hex_rgb(),
            ansi: self.ansi.map(Rgba::hex_rgb),
            brights: self.brights.map(Rgba::hex_rgb),
            background_focused: Some(self.background_focused.hex_rgb()),
            syntax_keyword: self.syntax_keyword.map(Rgba::hex_rgb),
            syntax_string: self.syntax_string.map(Rgba::hex_rgb),
            syntax_comment: self.syntax_comment.map(Rgba::hex_rgb),
            syntax_function: self.syntax_function.map(Rgba::hex_rgb),
            syntax_type: self.syntax_type.map(Rgba::hex_rgb),
            syntax_number: self.syntax_number.map(Rgba::hex_rgb),
            syntax_punctuation: self.syntax_punctuation.map(Rgba::hex_rgb),
            workbench: None,
            editor: None,
            chrome: None,
            controls: None,
            state: None,
            diagnostics: None,
            vcs: None,
            agent: None,
        };
        fill_resolved_roles(&mut spec, self);
        let mut colors = Vec::new();
        if let Ok(serde_json::Value::Object(root)) = serde_json::to_value(&spec) {
            collect_colors("", &serde_json::Value::Object(root), &mut colors);
        }
        let w = self.workbench;
        let e = self.editor;
        for (name, color) in [
            ("workbench.tab_active_bg", w.tab_active_bg),
            ("workbench.tab_inactive_bg", w.tab_inactive_bg),
            ("workbench.tab_inactive_text", w.tab_inactive_text),
            ("workbench.status_bg", w.status_bg),
            ("workbench.toast_bg", w.toast_bg),
            ("workbench.toast_text", w.toast_text),
            ("editor.syntax.plain", e.syntax.plain),
            ("editor.syntax.keyword", e.syntax.keyword),
            ("editor.syntax.string", e.syntax.string),
            ("editor.syntax.comment", e.syntax.comment),
            ("editor.syntax.function", e.syntax.function),
            ("editor.syntax.type", e.syntax.r#type),
            ("editor.syntax.number", e.syntax.number),
            ("editor.syntax.punctuation", e.syntax.punctuation),
        ] {
            colors.push((name.to_owned(), color));
        }
        colors
    }

    /// The set of distinct colours in [`Self::named_colors`].
    pub fn color_set(&self) -> std::collections::BTreeSet<Rgba> {
        self.named_colors()
            .into_iter()
            .map(|(_, color)| color)
            .collect()
    }

    pub fn workbench_palette(self) -> WorkbenchPalette {
        self.workbench
    }

    pub fn editor_palette(self) -> EditorPalette {
        self.editor
    }

    pub fn chrome_palette(self) -> ChromePalette {
        self.chrome
    }
    pub fn control_palette(self) -> ControlPalette {
        self.controls
    }
    pub fn state_palette(self) -> StatePalette {
        self.state
    }
    pub fn diagnostic_palette(self) -> DiagnosticPalette {
        self.diagnostics
    }
    pub fn vcs_palette(self) -> VcsPalette {
        self.vcs
    }
    pub fn agent_palette(self) -> AgentPalette {
        self.agent
    }
}

fn derived_workbench_palette(core: CoreTheme) -> WorkbenchPalette {
    if let Some(roles) = CatppuccinRoles::for_theme(core) {
        return roles.palette();
    }
    let structural = core.structural();
    WorkbenchPalette {
        surface_base: core.background,
        surface_chrome: core.background.blend(structural, 0.08),
        surface_panel: core.background,
        surface_raised: core.background.blend(core.foreground, 0.08),
        surface_selected: core.background.blend(core.foreground, 0.14),
        surface_hover: core.background.blend(core.foreground, 0.18),
        border_subtle: core.background.blend(core.foreground, 0.20),
        border_strong: core.background.blend(core.foreground, 0.30),
        text_primary: core.foreground,
        text_secondary: core.foreground.blend(core.background, 0.38),
        text_muted: core.foreground.blend(core.background, 0.56),
        accent_primary: core.ansi[5],
        accent_success: core.ansi[2],
        accent_warning: core.ansi[3],
        accent_danger: core.ansi[1],
        accent_info: core.ansi[6],
        tab_active_bg: core.background,
        tab_inactive_bg: core.background.blend(structural, 0.10),
        tab_inactive_text: core.foreground.blend(core.background, 0.42),
        status_bg: core.background.blend(structural, 0.12),
        toast_bg: core.background.blend(structural, 0.14),
        toast_text: core.foreground,
    }
}

fn derived_editor_palette(core: CoreTheme, w: WorkbenchPalette) -> EditorPalette {
    let comment = core
        .syntax_comment
        .unwrap_or_else(|| core.foreground.blend(core.background, 0.5));
    let punctuation = core
        .syntax_punctuation
        .unwrap_or_else(|| core.foreground.blend(core.background, 0.18));
    let function = core.syntax_function.unwrap_or(core.ansi[4]);
    let r#type = core.syntax_type.unwrap_or(core.ansi[6]);
    let string = core.syntax_string.unwrap_or(core.ansi[2]);
    let syntax = SyntaxPalette {
        plain: core.foreground,
        keyword: core.syntax_keyword.unwrap_or(core.ansi[5]),
        string,
        comment,
        function,
        r#type,
        number: core.syntax_number.unwrap_or(core.ansi[3]),
        punctuation,
    };
    let focused = |surface: Rgba| surface.blend(w.text_primary, 0.04);
    let gutter_background = core.background.blend(core.foreground, 0.03);
    EditorPalette {
        background: core.background,
        background_focused: core
            .background_focused
            .unwrap_or_else(|| focused(core.background)),
        foreground: core.foreground,
        muted: core.foreground.blend(core.background, 0.45),
        caret: core.cursor,
        selection: core.selection,
        current_line: core.background.blend(core.selection, 0.14),
        search_match: core.background.blend(core.ansi[3], 0.30),
        current_search_match: core.background.blend(core.ansi[3], 0.52),
        gutter_background,
        gutter_background_focused: focused(gutter_background),
        ime_preedit: core.background.blend(core.foreground, 0.08),
        gutter_foreground: core.foreground.blend(core.background, 0.6),
        gutter_separator: core.foreground.blend(core.background, 0.85),
        scrollbar_track: core.background,
        scrollbar_thumb: core.foreground.blend(core.background, 0.66),
        scrollbar_thumb_hover: core.foreground.blend(core.background, 0.50),
        active_tab_background: core.selection.blend(core.background, 0.5),
        syntax,
        syntax_rules: None,
        markup_heading: function,
        markup_bold: core.foreground,
        markup_italic: core.foreground.blend(r#type, 0.35),
        markup_code: string,
        markup_list: r#type,
        markup_quote: comment,
    }
}

fn derived_chrome_palette(w: WorkbenchPalette, core: CoreTheme) -> ChromePalette {
    let ink = core.dark;
    ChromePalette {
        titlebar_background: w.surface_chrome,
        sidebar_background: w.surface_chrome,
        panel_background: w.surface_panel,
        panel_border: w.border_subtle,
        pane_background: w.surface_base,
        pane_focused_background: core
            .background_focused
            .unwrap_or_else(|| w.surface_base.blend(w.text_primary, 0.04)),
        pane_border: w.border_subtle,
        scrim: ink.with_alpha(140),
        drawer_background: w.surface_chrome,
        drawer_foreground: w.text_primary,
        drawer_border: w.border_strong,
        popover_background: w.surface_raised,
        popover_foreground: w.text_primary,
        popover_border: w.border_strong,
        divider: w.border_subtle,
        divider_hover: w.border_strong,
        divider_active: w.accent_primary,
        tab_active_background: w.tab_active_bg,
        tab_active_foreground: w.text_primary,
        tab_active_border: w.accent_primary,
        tab_inactive_background: w.tab_inactive_bg,
        tab_inactive_foreground: w.tab_inactive_text,
        tab_hover_background: w.surface_hover,
        tab_pressed_background: w.surface_selected,
        tab_drop_indicator: w.accent_primary,
        tab_drag_preview_background: w.surface_raised,
        tab_drag_preview_border: w.border_strong,
        status_background: w.status_bg,
        status_foreground: w.text_secondary,
        status_border: w.border_strong,
        status_item_hover_background: w.surface_hover,
        status_item_hover_foreground: w.text_primary,
        status_mode_background: w.surface_selected,
        status_mode_foreground: w.accent_primary,
        status_mode_border: w.border_strong,
        menu_background: w.surface_raised,
        menu_foreground: w.text_primary,
        menu_border: w.border_strong,
        menu_hover_background: w.surface_hover,
        dialog_background: w.surface_raised,
        dialog_foreground: w.text_primary,
        dialog_border: w.border_strong,
        tooltip_background: w.surface_raised,
        tooltip_foreground: w.text_primary,
        tooltip_border: w.border_strong,
        toast_background: w.toast_bg,
        toast_foreground: w.toast_text,
        toast_border: w.border_strong,
        scrollbar_track: w.surface_panel,
        scrollbar_thumb: w.border_strong,
        scrollbar_thumb_hover: w.text_muted,
        scrollbar_thumb_active: w.text_secondary,
        shadow_drawer: ink.with_alpha(107),
        shadow_popover: ink.with_alpha(128),
        shadow_dialog: ink.with_alpha(158),
        shadow_toast: ink.with_alpha(122),
        shadow_tooltip: ink.with_alpha(97),
    }
}

fn derived_control_palette(w: WorkbenchPalette, core: CoreTheme) -> ControlPalette {
    let (light, dark) = (core.light, core.dark);
    ControlPalette {
        input_background: w.surface_base,
        input_foreground: w.text_primary,
        input_placeholder: w.text_muted,
        input_border: w.border_strong,
        input_border_hover: w.text_muted,
        input_border_focused: w.accent_primary,
        button_background: w.surface_raised,
        button_foreground: w.text_primary,
        button_border: w.border_strong,
        button_hover_background: w.surface_hover,
        button_hover_border: w.text_muted,
        button_pressed_background: w.surface_selected,
        button_pressed_border: w.accent_primary,
        button_primary_background: w.accent_primary,
        button_primary_foreground: w.surface_base,
        button_primary_border: w.accent_primary,
        button_primary_hover_background: w.accent_primary.blend(light, 0.12),
        button_primary_hover_foreground: w.surface_base,
        button_primary_hover_border: w.accent_primary.blend(light, 0.2),
        button_primary_pressed_background: w.accent_primary.blend(dark, 0.16),
        button_primary_pressed_foreground: w.surface_base,
        button_primary_pressed_border: w.accent_primary,
        button_danger_background: w.surface_base.blend(w.accent_danger, 0.18),
        button_danger_foreground: w.accent_danger,
        button_danger_border: w.accent_danger,
        button_danger_hover_background: w.surface_base.blend(w.accent_danger, 0.28),
        button_danger_hover_foreground: w.accent_danger.blend(light, 0.16),
        button_danger_hover_border: w.accent_danger.blend(light, 0.12),
        button_danger_pressed_background: w.surface_base.blend(w.accent_danger, 0.36),
        button_danger_pressed_foreground: w.accent_danger.blend(light, 0.2),
        button_danger_pressed_border: w.accent_danger,
        button_selected_background: w.surface_selected,
        button_selected_foreground: w.text_primary,
        button_selected_border: w.accent_primary,
        button_selected_hover_background: w.surface_selected.blend(w.accent_primary, 0.18),
        button_selected_hover_foreground: w.text_primary,
        button_selected_hover_border: w.accent_primary,
        button_selected_pressed_background: w.surface_selected.blend(w.surface_base, 0.25),
        button_selected_pressed_foreground: w.text_primary,
        button_selected_pressed_border: w.accent_primary,
        disabled_background: w.surface_panel,
        disabled_foreground: w.text_muted,
        disabled_border: w.border_subtle,
        segmented_track_background: w.surface_panel,
        segmented_track_border: w.border_strong,
        segmented_inactive_foreground: w.text_secondary,
        segmented_active_background: w.surface_selected,
        segmented_active_foreground: w.text_primary,
        segmented_active_border: w.accent_primary,
        segmented_active_hover_background: w.surface_selected.blend(w.accent_primary, 0.18),
        segmented_active_hover_foreground: w.text_primary,
        segmented_active_hover_border: w.accent_primary,
        segmented_active_pressed_background: w.surface_selected.blend(w.surface_base, 0.25),
        segmented_active_pressed_foreground: w.text_primary,
        segmented_active_pressed_border: w.accent_primary,
        checkbox_background: w.surface_base,
        checkbox_border: w.border_strong,
        checkbox_checked_background: w.accent_primary,
        checkbox_checked_foreground: w.surface_base,
        checkbox_checked_border: w.accent_primary,
    }
}

fn derived_state_palette(w: WorkbenchPalette) -> StatePalette {
    StatePalette {
        hover: w.surface_hover,
        active: w.surface_selected,
        selected: w.surface_selected,
        on_hover: w.text_primary,
        on_active: w.text_primary,
        on_selected: w.text_primary,
        border_default: w.border_subtle,
        border_strong: w.border_strong,
        focus_ring: w.accent_primary,
        focus_halo: w.surface_selected,
        disabled_foreground: w.text_muted,
        disabled_background: w.surface_panel,
        disabled_border: w.border_subtle,
        link: w.accent_info,
        link_hover: w.text_primary,
        text_selection: w.surface_selected,
        text_on_selection: w.text_primary,
    }
}

fn derived_diagnostic_palette(w: WorkbenchPalette) -> DiagnosticPalette {
    DiagnosticPalette {
        error_foreground: w.accent_danger,
        error_background: w.surface_base.blend(w.accent_danger, 0.18),
        warning_foreground: w.accent_warning,
        warning_background: w.surface_base.blend(w.accent_warning, 0.18),
        info_foreground: w.accent_info,
        info_background: w.surface_base.blend(w.accent_info, 0.18),
        hint_foreground: w.accent_primary,
        hint_background: w.surface_base.blend(w.accent_primary, 0.18),
    }
}

fn derived_vcs_palette(w: WorkbenchPalette) -> VcsPalette {
    VcsPalette {
        added_foreground: w.accent_success,
        added_background: w.surface_base.blend(w.accent_success, 0.16),
        added_gutter: w.accent_success,
        removed_foreground: w.accent_danger,
        removed_background: w.surface_base.blend(w.accent_danger, 0.16),
        removed_gutter: w.accent_danger,
        modified_foreground: w.accent_warning,
        modified_background: w.surface_base.blend(w.accent_warning, 0.16),
        modified_gutter: w.accent_warning,
        conflict_foreground: w.accent_warning,
        conflict_background: w.surface_base.blend(w.accent_warning, 0.22),
        conflict_gutter: w.accent_danger,
        staged: w.accent_success,
        untracked: w.accent_info,
        ignored: w.text_muted,
        renamed: w.accent_primary,
    }
}

fn derived_agent_palette(w: WorkbenchPalette) -> AgentPalette {
    AgentPalette {
        thinking_background: w.surface_base.blend(w.accent_primary, 0.12),
        thinking_border: w.accent_primary,
        thinking_foreground: w.text_primary,
        thinking_label: w.accent_primary,
        user_background: w.surface_raised,
        user_foreground: w.text_primary,
        assistant_foreground: w.text_primary,
        assistant_label: w.accent_primary,
        tool_background: w.surface_raised,
        tool_border: w.border_strong,
        tool_name: w.accent_info,
        tool_result: w.text_secondary,
        gate_background: w.surface_base.blend(w.accent_primary, 0.16),
        gate_border: w.accent_primary,
        gate_label: w.accent_primary,
        plan_done: w.accent_success,
        plan_active: w.accent_primary,
        plan_blocked: w.accent_danger,
        plan_queued: w.text_muted,
    }
}

macro_rules! apply_color_overrides {
    ($target:expr, $source:expr, [$($field:ident),* $(,)?]) => {
        if let Some(source) = $source {
            $(if let Some(value) = source.$field.as_deref().and_then(parse_hex_color) {
                $target.$field = value;
            })*
        }
    };
}

fn apply_workbench_overrides(target: &mut WorkbenchPalette, source: Option<&WorkbenchThemeSpec>) {
    apply_color_overrides!(
        target,
        source,
        [
            surface_base,
            surface_chrome,
            surface_panel,
            surface_raised,
            surface_selected,
            surface_hover,
            border_subtle,
            border_strong,
            text_primary,
            text_secondary,
            text_muted,
            accent_primary,
            accent_success,
            accent_warning,
            accent_danger,
            accent_info,
        ]
    );
}

fn apply_editor_overrides(target: &mut EditorPalette, source: Option<&EditorThemeSpec>) {
    apply_color_overrides!(
        target,
        source,
        [
            background,
            foreground,
            muted,
            caret,
            selection,
            current_line,
            search_match,
            current_search_match,
            gutter_background,
            gutter_foreground,
            gutter_separator,
            scrollbar_track,
            scrollbar_thumb,
            scrollbar_thumb_hover,
            active_tab_background,
            background_focused,
            gutter_background_focused,
            ime_preedit,
            markup_heading,
            markup_bold,
            markup_italic,
            markup_code,
            markup_list,
            markup_quote,
        ]
    );
}

fn apply_chrome_overrides(target: &mut ChromePalette, source: Option<&ChromeThemeSpec>) {
    apply_color_overrides!(
        target,
        source,
        [
            titlebar_background,
            sidebar_background,
            panel_background,
            panel_border,
            pane_background,
            pane_focused_background,
            pane_border,
            scrim,
            drawer_background,
            drawer_foreground,
            drawer_border,
            popover_background,
            popover_foreground,
            popover_border,
            divider,
            divider_hover,
            divider_active,
            tab_active_background,
            tab_active_foreground,
            tab_active_border,
            tab_inactive_background,
            tab_inactive_foreground,
            tab_hover_background,
            tab_pressed_background,
            tab_drop_indicator,
            tab_drag_preview_background,
            tab_drag_preview_border,
            status_background,
            status_foreground,
            status_border,
            status_item_hover_background,
            status_item_hover_foreground,
            status_mode_background,
            status_mode_foreground,
            status_mode_border,
            menu_background,
            menu_foreground,
            menu_border,
            menu_hover_background,
            dialog_background,
            dialog_foreground,
            dialog_border,
            tooltip_background,
            tooltip_foreground,
            tooltip_border,
            toast_background,
            toast_foreground,
            toast_border,
            scrollbar_track,
            scrollbar_thumb,
            scrollbar_thumb_hover,
            scrollbar_thumb_active,
            shadow_drawer,
            shadow_popover,
            shadow_dialog,
            shadow_toast,
            shadow_tooltip,
        ]
    );
}

fn apply_control_overrides(target: &mut ControlPalette, source: Option<&ControlThemeSpec>) {
    apply_color_overrides!(
        target,
        source,
        [
            input_background,
            input_foreground,
            input_placeholder,
            input_border,
            input_border_hover,
            input_border_focused,
            button_background,
            button_foreground,
            button_border,
            button_hover_background,
            button_hover_border,
            button_pressed_background,
            button_pressed_border,
            button_primary_background,
            button_primary_foreground,
            button_primary_border,
            button_primary_hover_background,
            button_primary_hover_foreground,
            button_primary_hover_border,
            button_primary_pressed_background,
            button_primary_pressed_foreground,
            button_primary_pressed_border,
            button_danger_background,
            button_danger_foreground,
            button_danger_border,
            button_danger_hover_background,
            button_danger_hover_foreground,
            button_danger_hover_border,
            button_danger_pressed_background,
            button_danger_pressed_foreground,
            button_danger_pressed_border,
            button_selected_background,
            button_selected_foreground,
            button_selected_border,
            button_selected_hover_background,
            button_selected_hover_foreground,
            button_selected_hover_border,
            button_selected_pressed_background,
            button_selected_pressed_foreground,
            button_selected_pressed_border,
            disabled_background,
            disabled_foreground,
            disabled_border,
            segmented_track_background,
            segmented_track_border,
            segmented_inactive_foreground,
            segmented_active_background,
            segmented_active_foreground,
            segmented_active_border,
            segmented_active_hover_background,
            segmented_active_hover_foreground,
            segmented_active_hover_border,
            segmented_active_pressed_background,
            segmented_active_pressed_foreground,
            segmented_active_pressed_border,
            checkbox_background,
            checkbox_border,
            checkbox_checked_background,
            checkbox_checked_foreground,
            checkbox_checked_border,
        ]
    );
}

fn apply_state_overrides(target: &mut StatePalette, source: Option<&StateThemeSpec>) {
    apply_color_overrides!(
        target,
        source,
        [
            hover,
            active,
            selected,
            on_hover,
            on_active,
            on_selected,
            border_default,
            border_strong,
            focus_ring,
            focus_halo,
            disabled_foreground,
            disabled_background,
            disabled_border,
            link,
            link_hover,
            text_selection,
            text_on_selection,
        ]
    );
}

fn apply_diagnostic_overrides(
    target: &mut DiagnosticPalette,
    source: Option<&DiagnosticThemeSpec>,
) {
    apply_color_overrides!(
        target,
        source,
        [
            error_foreground,
            error_background,
            warning_foreground,
            warning_background,
            info_foreground,
            info_background,
            hint_foreground,
            hint_background,
        ]
    );
}

fn apply_vcs_overrides(target: &mut VcsPalette, source: Option<&VcsThemeSpec>) {
    apply_color_overrides!(
        target,
        source,
        [
            added_foreground,
            added_background,
            added_gutter,
            removed_foreground,
            removed_background,
            removed_gutter,
            modified_foreground,
            modified_background,
            modified_gutter,
            conflict_foreground,
            conflict_background,
            conflict_gutter,
            staged,
            untracked,
            ignored,
            renamed,
        ]
    );
}

fn apply_agent_overrides(target: &mut AgentPalette, source: Option<&AgentThemeSpec>) {
    apply_color_overrides!(
        target,
        source,
        [
            thinking_background,
            thinking_border,
            thinking_foreground,
            thinking_label,
            user_background,
            user_foreground,
            assistant_foreground,
            assistant_label,
            tool_background,
            tool_border,
            tool_name,
            tool_result,
            gate_background,
            gate_border,
            gate_label,
            plan_done,
            plan_active,
            plan_blocked,
            plan_queued,
        ]
    );
}

#[derive(Clone, Copy)]
struct CatppuccinRoles {
    base: Rgba,
    mantle: Rgba,
    crust: Rgba,
    surface0: Rgba,
    surface1: Rgba,
    surface2: Rgba,
    text: Rgba,
    subtext1: Rgba,
    overlay0: Rgba,
    mauve: Rgba,
    red: Rgba,
    yellow: Rgba,
    green: Rgba,
    teal: Rgba,
}

impl CatppuccinRoles {
    fn for_theme(theme: CoreTheme) -> Option<Self> {
        if theme.background == Rgba::rgb(0x30, 0x34, 0x46)
            && theme.foreground == Rgba::rgb(0xc6, 0xd0, 0xf5)
        {
            Some(Self::frappe())
        } else if theme.background == Rgba::rgb(0x1e, 0x1e, 0x2e)
            && theme.foreground == Rgba::rgb(0xcd, 0xd6, 0xf4)
        {
            Some(Self::mocha())
        } else if theme.background == Rgba::rgb(0x24, 0x27, 0x3a)
            && theme.foreground == Rgba::rgb(0xca, 0xd3, 0xf5)
        {
            Some(Self::macchiato())
        } else if theme.background == Rgba::rgb(0xef, 0xf1, 0xf5)
            && theme.foreground == Rgba::rgb(0x4c, 0x4f, 0x69)
        {
            Some(Self::latte())
        } else {
            None
        }
    }

    fn from_hex(values: [&str; 13]) -> Self {
        let c = |value| parse_hex_color(value).expect("valid Catppuccin token");
        Self {
            base: c(values[0]),
            mantle: c(values[1]),
            crust: c(values[2]),
            surface0: c(values[3]),
            surface1: c(values[4]),
            surface2: c(values[5]),
            text: c(values[6]),
            subtext1: c(values[7]),
            overlay0: c(values[8]),
            mauve: c(values[9]),
            red: c(values[10]),
            yellow: c(values[11]),
            green: c(values[12]),
            teal: c(values[12]),
        }
    }

    fn frappe() -> Self {
        let mut roles = Self::from_hex([
            "#303446", "#292c3c", "#232634", "#414559", "#51576d", "#626880", "#c6d0f5", "#b5bfe2",
            "#737994", "#ca9ee6", "#e78284", "#e5c890", "#a6d189",
        ]);
        roles.teal = parse_hex_color("#81c8be").unwrap();
        roles
    }
    fn mocha() -> Self {
        let mut roles = Self::from_hex([
            "#1e1e2e", "#181825", "#11111b", "#313244", "#45475a", "#585b70", "#cdd6f4", "#bac2de",
            "#6c7086", "#cba6f7", "#f38ba8", "#f9e2af", "#a6e3a1",
        ]);
        roles.teal = parse_hex_color("#94e2d5").unwrap();
        roles
    }
    fn macchiato() -> Self {
        let mut roles = Self::from_hex([
            "#24273a", "#1e2030", "#181926", "#363a4f", "#494d64", "#5b6078", "#cad3f5", "#b8c0e0",
            "#6e738d", "#c6a0f6", "#ed8796", "#eed49f", "#a6da95",
        ]);
        roles.teal = parse_hex_color("#8bd5ca").unwrap();
        roles
    }
    fn latte() -> Self {
        let mut roles = Self::from_hex([
            "#eff1f5", "#e6e9ef", "#dce0e8", "#ccd0da", "#bcc0cc", "#acb0be", "#4c4f69", "#5c5f77",
            "#9ca0b0", "#8839ef", "#d20f39", "#df8e1d", "#40a02b",
        ]);
        roles.teal = parse_hex_color("#179299").unwrap();
        roles
    }

    fn palette(self) -> WorkbenchPalette {
        WorkbenchPalette {
            surface_base: self.base,
            surface_chrome: self.mantle,
            surface_panel: self.base,
            surface_raised: self.surface0,
            surface_selected: self.surface0,
            surface_hover: self.surface1,
            border_subtle: self.surface1,
            border_strong: self.surface2,
            text_primary: self.text,
            text_secondary: self.subtext1,
            text_muted: self.overlay0,
            accent_primary: self.mauve,
            accent_success: self.green,
            accent_warning: self.yellow,
            accent_danger: self.red,
            accent_info: self.teal,
            tab_active_bg: self.base,
            tab_inactive_bg: self.mantle,
            tab_inactive_text: self.overlay0,
            status_bg: self.crust,
            toast_bg: self.mantle,
            toast_text: self.text,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("theme validation failed: {0}")]
    Validation(String),
    #[error("unknown theme: {0}")]
    NotFound(String),
    #[error("failed to read theme file {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse theme: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("failed to write theme: {0}")]
    Write(#[from] std::io::Error),
}

#[derive(Debug)]
pub struct ThemeLibrary {
    themes: BTreeMap<String, ThemeSpec>,
}

impl ThemeLibrary {
    pub fn builtins() -> Self {
        Self {
            themes: builtin_themes()
                .into_iter()
                .map(|theme| (theme.name.clone(), theme))
                .collect(),
        }
    }

    pub fn load(directory: &Path) -> (Self, Vec<String>) {
        let mut library = Self::builtins();
        let mut warnings = Vec::new();
        if let Err(error) = fs::create_dir_all(directory) {
            warnings.push(format!(
                "failed to prepare theme directory {}: {error}",
                directory.display()
            ));
            return (library, warnings);
        }
        match fs::read_dir(directory) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|value| value.to_str()) != Some("json") {
                        continue;
                    }
                    match Self::read_file(&path) {
                        Ok(theme) => {
                            if is_ultra_theme(&theme.name)
                                || library.themes.contains_key(&theme.name)
                            {
                                warnings.push(format!(
                                    "custom theme {:?} cannot shadow an existing theme",
                                    theme.name
                                ));
                            } else {
                                library.themes.insert(theme.name.clone(), theme);
                            }
                        }
                        Err(error) => warnings.push(error.to_string()),
                    }
                }
            }
            Err(error) => warnings.push(format!("failed to list {}: {error}", directory.display())),
        }
        (library, warnings)
    }

    pub fn read_file(path: &Path) -> Result<ThemeSpec, ThemeError> {
        let raw = fs::read_to_string(path).map_err(|source| ThemeError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let theme: ThemeSpec = serde_json::from_str(&raw)?;
        theme.validate()?;
        Ok(theme)
    }

    pub fn get(&self, name: &str) -> Option<&ThemeSpec> {
        self.themes.get(name)
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.themes.keys().map(String::as_str)
    }
    pub fn resolve(&self, name: &str) -> Option<ResolvedTheme> {
        self.get(name).map(ThemeSpec::resolve)
    }
}

pub fn parse_hex_color(value: &str) -> Option<Rgba> {
    let hex = value.trim().trim_start_matches('#');
    if !matches!(hex.len(), 6 | 8) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    if hex.len() == 6 {
        Some(Rgba::rgb(
            ((value >> 16) & 0xff) as u8,
            ((value >> 8) & 0xff) as u8,
            (value & 0xff) as u8,
        ))
    } else {
        Some(Rgba {
            r: ((value >> 24) & 0xff) as u8,
            g: ((value >> 16) & 0xff) as u8,
            b: ((value >> 8) & 0xff) as u8,
            a: (value & 0xff) as u8,
        })
    }
}

fn validate_color(label: &str, value: &str) -> Result<(), ThemeError> {
    parse_hex_color(value)
        .ok_or_else(|| ThemeError::Validation(format!("invalid {label} color: {value}")))?;
    Ok(())
}

fn collect_colors(path: &str, value: &serde_json::Value, colors: &mut Vec<(String, Rgba)>) {
    let join = |key: &str| {
        if path.is_empty() {
            key.to_owned()
        } else {
            format!("{path}.{key}")
        }
    };
    match value {
        serde_json::Value::String(text) => {
            if let Some(color) = parse_hex_color(text) {
                colors.push((path.to_owned(), color));
            }
        }
        serde_json::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                collect_colors(&join(&index.to_string()), item, colors);
            }
        }
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                if key != "name" {
                    collect_colors(&join(key), item, colors);
                }
            }
        }
        _ => {}
    }
}

fn validate_color_value(label: &str, value: &serde_json::Value) -> Result<(), ThemeError> {
    match value {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::String(value) => validate_color(label, value),
        serde_json::Value::Object(values) => values
            .iter()
            .try_for_each(|(name, value)| validate_color_value(&format!("{label}.{name}"), value)),
        _ => Err(ThemeError::Validation(format!(
            "invalid authored color value at {label}"
        ))),
    }
}

fn theme(
    name: &str,
    background: &str,
    foreground: &str,
    cursor: &str,
    selection: &str,
    ansi: [&str; 8],
    brights: [&str; 8],
) -> ThemeSpec {
    ThemeSpec {
        schema_version: THEME_SCHEMA_VERSION,
        name: name.into(),
        background: background.into(),
        foreground: foreground.into(),
        cursor: cursor.into(),
        selection: selection.into(),
        ansi: ansi.map(str::to_owned),
        brights: brights.map(str::to_owned),
        background_focused: None,
        syntax_keyword: None,
        syntax_string: None,
        syntax_comment: None,
        syntax_function: None,
        syntax_type: None,
        syntax_number: None,
        syntax_punctuation: None,
        workbench: None,
        editor: None,
        chrome: None,
        controls: None,
        state: None,
        diagnostics: None,
        vcs: None,
        agent: None,
    }
}

/// Official palettes precede third-party themes when explicitly enabled.
pub fn builtin_themes() -> Vec<ThemeSpec> {
    #[cfg(feature = "ultra-themes")]
    {
        let mut themes: Vec<ThemeSpec> = UltraPalette::ALL.map(UltraPalette::theme).into();
        themes.extend(third_party_themes());
        themes
    }
    #[cfg(not(feature = "ultra-themes"))]
    third_party_themes()
}

fn third_party_themes() -> Vec<ThemeSpec> {
    vec![
        theme(
            "Catppuccin Mocha",
            "#1e1e2e",
            "#cdd6f4",
            "#f5e0dc",
            "#45475a",
            [
                "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#f5c2e7", "#94e2d5",
                "#bac2de",
            ],
            [
                "#585b70", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#f5c2e7", "#94e2d5",
                "#a6adc8",
            ],
        )
        .with_syntax([
            "#cba6f7", "#a6e3a1", "#6c7086", "#89b4fa", "#f9e2af", "#fab387", "#9399b2",
        ]),
        theme(
            "Catppuccin Latte",
            "#eff1f5",
            "#4c4f69",
            "#dc8a78",
            "#ccd0da",
            [
                "#5c5f77", "#d20f39", "#40a02b", "#df8e1d", "#1e66f5", "#ea76cb", "#179299",
                "#acb0be",
            ],
            [
                "#6c6f85", "#d20f39", "#40a02b", "#df8e1d", "#1e66f5", "#ea76cb", "#179299",
                "#bcc0cc",
            ],
        )
        .with_syntax([
            "#8839ef", "#40a02b", "#9ca0b0", "#1e66f5", "#df8e1d", "#fe640b", "#7c7f93",
        ]),
        theme(
            "Catppuccin Frappe",
            "#303446",
            "#c6d0f5",
            "#f2d5cf",
            "#f2d5cf",
            [
                "#51576d", "#e78284", "#a6d189", "#e5c890", "#8caaee", "#f4b8e4", "#81c8be",
                "#b5bfe2",
            ],
            [
                "#626880", "#e78284", "#a6d189", "#e5c890", "#8caaee", "#f4b8e4", "#81c8be",
                "#a5adce",
            ],
        )
        .with_syntax([
            "#ca9ee6", "#a6d189", "#737994", "#8caaee", "#e5c890", "#ef9f76", "#949cbb",
        ]),
        theme(
            "Catppuccin Macchiato",
            "#24273a",
            "#cad3f5",
            "#f4dbd6",
            "#494d64",
            [
                "#494d64", "#ed8796", "#a6da95", "#eed49f", "#8aadf4", "#f5bde6", "#8bd5ca",
                "#b8c0e0",
            ],
            [
                "#5b6078", "#ed8796", "#a6da95", "#eed49f", "#8aadf4", "#f5bde6", "#8bd5ca",
                "#a5adcb",
            ],
        )
        .with_syntax([
            "#c6a0f6", "#a6da95", "#6e738d", "#8aadf4", "#eed49f", "#f5a97f", "#939ab7",
        ]),
        theme(
            "Tokyo Night",
            "#1a1b26",
            "#c0caf5",
            "#c0caf5",
            "#33467c",
            [
                "#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff",
                "#a9b1d6",
            ],
            [
                "#414868", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff",
                "#c0caf5",
            ],
        )
        .with_syntax([
            "#bb9af7", "#9ece6a", "#565f89", "#7aa2f7", "#2ac3de", "#ff9e64", "#89ddff",
        ]),
        theme(
            "Rose Pine",
            "#191724",
            "#e0def4",
            "#ebbcba",
            "#403d52",
            [
                "#26233a", "#eb6f92", "#31748f", "#f6c177", "#9ccfd8", "#c4a7e7", "#ebbcba",
                "#e0def4",
            ],
            [
                "#6e6a86", "#eb6f92", "#31748f", "#f6c177", "#9ccfd8", "#c4a7e7", "#ebbcba",
                "#e0def4",
            ],
        )
        .with_syntax([
            "#c4a7e7", "#f6c177", "#6e6a86", "#ebbcba", "#9ccfd8", "#ebbcba", "#908caa",
        ]),
        theme(
            "Nord",
            "#2e3440",
            "#d8dee9",
            "#88c0d0",
            "#434c5e",
            [
                "#3b4252", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#88c0d0",
                "#e5e9f0",
            ],
            [
                "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#8fbcbb",
                "#eceff4",
            ],
        )
        .with_syntax([
            "#81a1c1", "#a3be8c", "#616e88", "#88c0d0", "#8fbcbb", "#b48ead", "#81a1c1",
        ]),
        theme(
            "Gruvbox Dark",
            "#282828",
            "#ebdbb2",
            "#fe8019",
            "#3c3836",
            [
                "#282828", "#cc241d", "#98971a", "#d79921", "#458588", "#b16286", "#689d6a",
                "#a89984",
            ],
            [
                "#928374", "#fb4934", "#b8bb26", "#fabd2f", "#83a598", "#d3869b", "#8ec07c",
                "#fbf1c7",
            ],
        )
        .with_syntax([
            "#fb4934", "#b8bb26", "#928374", "#fabd2f", "#83a598", "#d3869b", "#a89984",
        ]),
        theme(
            "One Dark",
            "#282c34",
            "#abb2bf",
            "#61afef",
            "#3e4452",
            [
                "#282c34", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2",
                "#dcdfe4",
            ],
            [
                "#5c6370", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2",
                "#ffffff",
            ],
        )
        .with_syntax([
            "#c678dd", "#98c379", "#5c6370", "#61afef", "#e5c07b", "#d19a66", "#abb2bf",
        ]),
        theme(
            "Solarized Dark",
            "#002b36",
            "#93a1a1",
            "#d33682",
            "#073642",
            [
                "#073642", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198",
                "#eee8d5",
            ],
            [
                "#002b36", "#cb4b16", "#586e75", "#657b83", "#839496", "#6c71c4", "#93a1a1",
                "#fdf6e3",
            ],
        )
        .with_syntax([
            "#859900", "#2aa198", "#586e75", "#268bd2", "#b58900", "#d33682", "#93a1a1",
        ]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_match_existing_theme_count() {
        let themes = builtin_themes();
        assert_eq!(
            themes.len(),
            if cfg!(feature = "ultra-themes") {
                13
            } else {
                10
            }
        );
        assert_eq!(themes[0].name, DEFAULT_THEME_NAME);
        assert_eq!(
            themes.iter().filter(|t| is_ultra_theme(&t.name)).count(),
            themes.len() - 10
        );
        assert!(
            ThemeLibrary::builtins()
                .resolve(DEFAULT_THEME_NAME)
                .is_some()
        );
    }

    #[test]
    fn frappe_roles_are_exact() {
        let library = ThemeLibrary::builtins();
        let resolved = library.resolve("Catppuccin Frappe").unwrap();
        let workbench = resolved.workbench_palette();
        assert_eq!(workbench.surface_base, Rgba::rgb(0x30, 0x34, 0x46));
        assert_eq!(workbench.surface_chrome, Rgba::rgb(0x29, 0x2c, 0x3c));
        assert_eq!(workbench.status_bg, Rgba::rgb(0x23, 0x26, 0x34));
        assert_eq!(workbench.text_primary, Rgba::rgb(0xc6, 0xd0, 0xf5));
        assert_eq!(workbench.accent_primary, Rgba::rgb(0xca, 0x9e, 0xe6));
    }

    #[test]
    fn old_json_without_syntax_fields_remains_valid() {
        let raw = r##"{"name":"Custom","background":"#000000","foreground":"#ffffff","cursor":"#ffffff","selection":"#333333","ansi":["#000000","#111111","#222222","#333333","#444444","#555555","#666666","#777777"],"brights":["#888888","#999999","#aaaaaa","#bbbbbb","#cccccc","#dddddd","#eeeeee","#ffffff"]}"##;
        let spec: ThemeSpec = serde_json::from_str(raw).unwrap();
        spec.validate().unwrap();
        assert_eq!(spec.schema_version, 1);
        assert!(spec.syntax_keyword.is_none());

        let resolved = spec.resolve();
        let editor = resolved.editor_palette();
        assert_eq!(editor.background, Rgba::BLACK);
        assert_eq!(editor.foreground, Rgba::WHITE);
        assert_eq!(editor.caret, Rgba::WHITE);
        assert_eq!(editor.syntax.keyword, resolved.ansi[5]);
        assert_eq!(editor.syntax.string, resolved.ansi[2]);
        assert_eq!(editor.syntax.function, resolved.ansi[4]);
        assert_eq!(editor.syntax.r#type, resolved.ansi[6]);
        assert_eq!(editor.syntax.number, resolved.ansi[3]);
    }

    #[test]
    fn legacy_theme_normalizes_to_a_complete_schema_two_document() {
        let raw = r##"{"name":"Legacy","background":"#000000","foreground":"#ffffff","cursor":"#ffffff","selection":"#333333","ansi":["#000000","#111111","#222222","#333333","#444444","#555555","#666666","#777777"],"brights":["#888888","#999999","#aaaaaa","#bbbbbb","#cccccc","#dddddd","#eeeeee","#ffffff"]}"##;
        let legacy: ThemeSpec = serde_json::from_str(raw).unwrap();
        let normalized = legacy.normalized();

        assert_eq!(normalized.schema_version, THEME_SCHEMA_VERSION);
        assert!(normalized.workbench.is_some());
        assert!(normalized.editor.is_some());
        assert!(normalized.chrome.is_some());
        assert!(normalized.controls.is_some());
        assert!(normalized.state.is_some());
        assert!(normalized.diagnostics.is_some());
        assert!(normalized.vcs.is_some());
        assert!(normalized.agent.is_some());
        assert_eq!(normalized.resolve(), legacy.resolve());

        let encoded = serde_json::to_string_pretty(&normalized).unwrap();
        let decoded: ThemeSpec = serde_json::from_str(&encoded).unwrap();
        decoded.validate().unwrap();
        assert_eq!(decoded.resolve(), legacy.resolve());
    }

    #[test]
    fn partial_schema_two_groups_fall_back_field_by_field() {
        let mut spec = builtin_themes()
            .into_iter()
            .find(|theme| theme.name == "Catppuccin Frappe")
            .unwrap();
        let derived = spec.resolve();
        spec.controls = Some(ControlThemeSpec {
            input_border_focused: Some("#123456".into()),
            ..ControlThemeSpec::default()
        });
        let resolved = spec.resolve();

        assert_eq!(
            resolved.controls.input_border_focused,
            Rgba::rgb(0x12, 0x34, 0x56)
        );
        assert_eq!(
            resolved.controls.button_background,
            derived.controls.button_background
        );
        assert_eq!(resolved.chrome, derived.chrome);
    }

    #[test]
    fn invalid_schema_two_role_rejects_the_entire_theme() {
        let mut spec = builtin_themes().remove(0).normalized();
        spec.controls.as_mut().unwrap().checkbox_border = Some("not-a-color".into());
        let error = spec.validate().unwrap_err().to_string();
        assert!(error.contains("controls.checkbox_border"), "{error}");
    }

    #[test]
    fn schema_two_preserves_authored_alpha_channels() {
        let parsed = parse_hex_color("#0000008c").unwrap();
        assert_eq!(
            parsed,
            Rgba {
                r: 0,
                g: 0,
                b: 0,
                a: 0x8c,
            }
        );
        assert_eq!(parsed.hex_rgb(), "#0000008c");

        #[cfg(feature = "ultra-themes")]
        let normalized = UltraPalette::Dusk.theme().normalized();
        #[cfg(feature = "ultra-themes")]
        assert_eq!(
            normalized.chrome.unwrap().scrim.as_deref(),
            Some("#0000008c")
        );
    }

    #[test]
    fn every_builtin_resolves_a_complete_editor_palette() {
        for spec in builtin_themes() {
            let resolved = spec.resolve();
            let editor = resolved.editor_palette();

            assert_eq!(editor.background, resolved.background, "{}", spec.name);
            assert_eq!(editor.foreground, resolved.foreground, "{}", spec.name);
            assert_eq!(editor.caret, resolved.cursor, "{}", spec.name);
            assert_eq!(editor.syntax.plain, resolved.foreground, "{}", spec.name);
            assert_ne!(
                editor.scrollbar_thumb, editor.scrollbar_track,
                "{}",
                spec.name
            );
            assert_ne!(
                editor.current_search_match, editor.background,
                "{}",
                spec.name
            );
        }
    }
}
