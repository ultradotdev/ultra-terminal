//! The three Ultra themes, built from the `ultra-design-tokens` exports.
//!
//! `vendor/ultra-design-tokens` (a git submodule pinned to a release tag) is
//! the source of truth. Nothing in this module authors a colour: every app
//! role is a [`Recipe`] over the palette's tokens, and [`ROLE_MAP`] lists the
//! recipe for every role the app paints. A recipe is either a token copied
//! verbatim, a TextMate rule colour, or one of a few documented derivations
//! (an sRGB mix of two tokens, a token at another alpha, or the bright/tint
//! tier of a token's accent hue).
//!
//! The tests in this crate prove that the Ultra themes resolve to exactly
//! these recipes and that they keep the design system's rules (role hues,
//! the area rule, and the contrast targets published in `CONTRAST.md`).

use std::{collections::BTreeMap, sync::OnceLock};

use serde::Deserialize;

use crate::{
    Rgba, SyntaxRules, THEME_SCHEMA_VERSION, ThemeSpec, TokenFontStyle, TokenRule, parse_hex_color,
};

/// The `ultra-design-tokens` release this build is pinned to. Bump it together
/// with the submodule; the tests fail when the two disagree.
pub const ULTRA_DESIGN_TOKENS_VERSION: &str = "1.0.0";

/// Accent hues, in the order the design system lists them.
pub const ULTRA_HUES: [&str; 11] = [
    "ember", "quartz", "copper", "brass", "fern", "jade", "glacier", "azure", "cobalt", "orchid",
    "blossom",
];

/// Semantic roles each palette exports under `role.<role>.<field>`.
pub const ULTRA_ROLES: [&str; 9] = [
    "primary",
    "confirm",
    "secondary",
    "info",
    "cancel",
    "danger",
    "warn",
    "agent",
    "tool",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UltraPalette {
    Dusk,
    Vivid,
    Broadcast,
}

impl UltraPalette {
    pub const ALL: [Self; 3] = [Self::Dusk, Self::Vivid, Self::Broadcast];

    /// Palette id used by the token exports (`themes/<id>.json`).
    pub const fn id(self) -> &'static str {
        match self {
            Self::Dusk => "dusk",
            Self::Vivid => "vivid",
            Self::Broadcast => "broadcast",
        }
    }

    /// Theme name shown in Ultra Terminal; equal to the export's `name`.
    pub const fn theme_name(self) -> &'static str {
        match self {
            Self::Dusk => "Ultra Dusk",
            Self::Vivid => "Ultra Vivid",
            Self::Broadcast => "Ultra Broadcast",
        }
    }

    pub fn from_theme_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|palette| palette.theme_name() == name)
    }

    /// Raw JSON export, embedded at compile time from the pinned submodule.
    pub const fn source(self) -> &'static str {
        match self {
            Self::Dusk => include_str!("../../../vendor/ultra-design-tokens/themes/dusk.json"),
            Self::Vivid => include_str!("../../../vendor/ultra-design-tokens/themes/vivid.json"),
            Self::Broadcast => {
                include_str!("../../../vendor/ultra-design-tokens/themes/broadcast.json")
            }
        }
    }

    pub fn tokens(self) -> &'static UltraTokens {
        static TOKENS: [OnceLock<UltraTokens>; 3] =
            [OnceLock::new(), OnceLock::new(), OnceLock::new()];
        TOKENS[self as usize].get_or_init(|| {
            UltraTokens::parse(self.source())
                .unwrap_or_else(|error| panic!("invalid {} token export: {error}", self.id()))
        })
    }

    /// The palette's TextMate `tokenColors` rules, in export order. The code
    /// editor colours every token by matching its scope stack against these.
    pub fn syntax_rules(self) -> SyntaxRules {
        SyntaxRules::new(self.tokens().token_rules())
    }

    /// The fully authored theme: every role resolved through [`ROLE_MAP`].
    pub fn theme(self) -> ThemeSpec {
        static THEMES: [OnceLock<ThemeSpec>; 3] =
            [OnceLock::new(), OnceLock::new(), OnceLock::new()];
        THEMES[self as usize]
            .get_or_init(|| {
                build_theme(self)
                    .unwrap_or_else(|error| panic!("cannot build {}: {error}", self.theme_name()))
            })
            .clone()
    }
}

/// Raw JSON shape of a `themes/<palette>.json` export.
#[derive(Deserialize)]
struct ExportDocument {
    name: String,
    palette: String,
    #[serde(rename = "type")]
    kind: String,
    version: String,
    tokens: BTreeMap<String, String>,
    #[serde(rename = "tokenColors")]
    token_colors: Vec<ExportTokenColor>,
}

#[derive(Deserialize)]
struct ExportTokenColor {
    name: String,
    scope: ExportScope,
    settings: ExportTokenSettings,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ExportScope {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct ExportTokenSettings {
    foreground: Option<String>,
    #[serde(rename = "fontStyle")]
    font_style: Option<String>,
}

/// One palette's tokens, parsed.
#[derive(Clone, Debug)]
pub struct UltraTokens {
    pub name: String,
    pub palette: String,
    pub kind: String,
    pub version: String,
    colors: BTreeMap<String, Rgba>,
    styles: BTreeMap<String, String>,
    rules: Vec<TokenRule>,
}

impl UltraTokens {
    pub fn parse(source: &str) -> Result<Self, String> {
        let document: ExportDocument =
            serde_json::from_str(source).map_err(|error| error.to_string())?;
        let mut colors = BTreeMap::new();
        let mut styles = BTreeMap::new();
        for (key, value) in document.tokens {
            if value.starts_with('#') {
                let color = parse_hex_color(&value)
                    .ok_or_else(|| format!("token {key} is not a colour: {value}"))?;
                colors.insert(key, color);
            } else if key.ends_with("-style") {
                styles.insert(key, value);
            } else {
                return Err(format!("token {key} has an unknown value: {value}"));
            }
        }
        let rules = document
            .token_colors
            .into_iter()
            .map(|rule| {
                let foreground = rule
                    .settings
                    .foreground
                    .map(|value| {
                        parse_hex_color(&value)
                            .ok_or_else(|| format!("rule {} has colour {value}", rule.name))
                    })
                    .transpose()?;
                let font_style = rule
                    .settings
                    .font_style
                    .as_deref()
                    .map(TokenFontStyle::parse)
                    .transpose()
                    .map_err(|error| format!("rule {}: {error}", rule.name))?;
                let scopes = match rule.scope {
                    ExportScope::One(scope) => scope.split(',').map(str::to_owned).collect(),
                    ExportScope::Many(scopes) => scopes,
                };
                let scopes: Vec<String> = scopes
                    .iter()
                    .map(|scope| scope.trim().to_owned())
                    .filter(|scope| !scope.is_empty())
                    .collect();
                if scopes.is_empty() {
                    return Err(format!("rule {} has no scope", rule.name));
                }
                Ok(TokenRule {
                    name: rule.name,
                    scopes,
                    foreground,
                    font_style,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self {
            name: document.name,
            palette: document.palette,
            kind: document.kind,
            version: document.version,
            colors,
            styles,
            rules,
        })
    }

    pub fn get(&self, key: &str) -> Option<Rgba> {
        self.colors.get(key).copied()
    }

    pub fn colors(&self) -> impl Iterator<Item = (&str, Rgba)> {
        self.colors
            .iter()
            .map(|(key, color)| (key.as_str(), *color))
    }

    pub fn style(&self, key: &str) -> Option<&str> {
        self.styles.get(key).map(String::as_str)
    }

    /// Foreground of a TextMate `tokenColors` rule, by rule name.
    pub fn rule(&self, name: &str) -> Option<Rgba> {
        self.rules
            .iter()
            .find(|rule| rule.name == name)
            .and_then(|rule| rule.foreground)
    }

    /// Rule names and foregrounds (rules that set one).
    pub fn rules(&self) -> impl Iterator<Item = (&str, Rgba)> {
        self.rules
            .iter()
            .filter_map(|rule| Some((rule.name.as_str(), rule.foreground?)))
    }

    /// Every `tokenColors` rule, in export order.
    pub fn token_rules(&self) -> &[TokenRule] {
        &self.rules
    }

    fn require(&self, key: &str) -> Result<Rgba, String> {
        self.get(key)
            .ok_or_else(|| format!("missing token {key} in {}", self.palette))
    }

    /// The accent hue a colour belongs to: the hue whose vivid, bright or
    /// text tier equals it.
    pub fn hue_of(&self, color: Rgba) -> Option<&'static str> {
        ULTRA_HUES.into_iter().find(|hue| {
            ["vivid", "bright", "text"]
                .iter()
                .any(|tier| self.get(&format!("accent.{hue}.{tier}")) == Some(color))
        })
    }

    /// Every colour in one hue family: its five accent tiers.
    pub fn hue_family(&self, hue: &str) -> Vec<Rgba> {
        ["vivid", "bright", "text", "tint", "tint-border"]
            .iter()
            .filter_map(|tier| self.get(&format!("accent.{hue}.{tier}")))
            .collect()
    }

    /// Full-strength accent colours (vivid, bright and text tiers). The area
    /// rule keeps these off anything larger than about 60px.
    pub fn full_accents(&self) -> Vec<Rgba> {
        ULTRA_HUES
            .iter()
            .flat_map(|hue| {
                ["vivid", "bright", "text"]
                    .iter()
                    .filter_map(move |tier| self.get(&format!("accent.{hue}.{tier}")))
            })
            .collect()
    }
}

/// How an app role gets its colour from a palette's tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recipe {
    /// A token, verbatim.
    Token(&'static str),
    /// The foreground of a TextMate `tokenColors` rule, verbatim.
    Rule(&'static str),
    /// `from` mixed toward `toward` by `percent` in sRGB (rounded per channel).
    Mix {
        from: &'static str,
        toward: &'static str,
        percent: u8,
    },
    /// A token's RGB at another alpha (shadows use the scrim ink).
    Alpha(&'static str, u8),
    /// The bright tier of the accent hue the token belongs to.
    Bright(&'static str),
    /// The tint tier of the accent hue the token belongs to.
    Tint(&'static str),
}

impl Recipe {
    pub fn evaluate(self, tokens: &UltraTokens) -> Result<Rgba, String> {
        match self {
            Self::Token(key) => tokens.require(key),
            Self::Rule(name) => tokens
                .rule(name)
                .ok_or_else(|| format!("missing tokenColors rule {name:?} in {}", tokens.palette)),
            Self::Mix {
                from,
                toward,
                percent,
            } => Ok(tokens
                .require(from)?
                .blend(tokens.require(toward)?, f32::from(percent) / 100.0)),
            Self::Alpha(key, alpha) => Ok(tokens.require(key)?.with_alpha(alpha)),
            Self::Bright(key) | Self::Tint(key) => {
                let color = tokens.require(key)?;
                let hue = tokens
                    .hue_of(color)
                    .ok_or_else(|| format!("token {key} is not an accent in {}", tokens.palette))?;
                let tier = if matches!(self, Self::Bright(_)) {
                    "bright"
                } else {
                    "tint"
                };
                tokens.require(&format!("accent.{hue}.{tier}"))
            }
        }
    }

    /// Token keys this recipe reads.
    pub fn inputs(self) -> Vec<&'static str> {
        match self {
            Self::Token(key) | Self::Alpha(key, _) | Self::Bright(key) | Self::Tint(key) => {
                vec![key]
            }
            Self::Mix { from, toward, .. } => vec![from, toward],
            Self::Rule(_) => Vec::new(),
        }
    }
}

use Recipe::{Alpha, Bright, Rule, Tint, Token as T};

const fn mix(from: &'static str, toward: &'static str, percent: u8) -> Recipe {
    Recipe::Mix {
        from,
        toward,
        percent,
    }
}

/// Every colour role of [`ThemeSpec`] and the recipe that fills it. Keys are
/// the role's serialized path (`group.field`; core roles are top-level, ANSI
/// slots are `ansi.N` / `brights.N`). The tests require this table to cover
/// every role, so a role added to the theme model without a recipe fails CI.
pub const ROLE_MAP: &[(&str, Recipe)] = &[
    // Terminal and syntax core.
    ("background", T("terminal.background")),
    (
        "background_focused",
        mix("terminal.background", "text.primary", 4),
    ),
    ("foreground", T("terminal.foreground")),
    ("cursor", T("terminal.cursor")),
    ("selection", T("terminal.selection")),
    ("ansi.0", T("terminal.ansi-black")),
    ("ansi.1", T("terminal.ansi-red")),
    ("ansi.2", T("terminal.ansi-green")),
    ("ansi.3", T("terminal.ansi-yellow")),
    ("ansi.4", T("terminal.ansi-blue")),
    ("ansi.5", T("terminal.ansi-magenta")),
    ("ansi.6", T("terminal.ansi-cyan")),
    ("ansi.7", T("terminal.ansi-white")),
    ("brights.0", T("terminal.ansi-bright-black")),
    ("brights.1", T("terminal.ansi-bright-red")),
    ("brights.2", T("terminal.ansi-bright-green")),
    ("brights.3", T("terminal.ansi-bright-yellow")),
    ("brights.4", T("terminal.ansi-bright-blue")),
    ("brights.5", T("terminal.ansi-bright-magenta")),
    ("brights.6", T("terminal.ansi-bright-cyan")),
    ("brights.7", T("terminal.ansi-bright-white")),
    ("syntax_keyword", T("syntax.keyword")),
    ("syntax_string", T("syntax.string")),
    ("syntax_comment", T("syntax.comment")),
    ("syntax_function", T("syntax.function")),
    ("syntax_type", T("syntax.type")),
    ("syntax_number", T("syntax.number")),
    ("syntax_punctuation", T("syntax.punctuation")),
    // Workbench.
    ("workbench.surface_base", T("surface.canvas")),
    ("workbench.surface_chrome", T("surface.well")),
    ("workbench.surface_panel", T("surface.well")),
    ("workbench.surface_raised", T("surface.card")),
    ("workbench.surface_selected", T("state.surface-selected")),
    ("workbench.surface_hover", T("state.surface-hover")),
    ("workbench.border_subtle", T("border.hairline")),
    ("workbench.border_strong", T("border.strong")),
    ("workbench.text_primary", T("text.primary")),
    ("workbench.text_secondary", T("text.secondary")),
    ("workbench.text_muted", T("text.muted")),
    ("workbench.accent_primary", T("brand.default")),
    ("workbench.accent_success", T("role.confirm.text")),
    ("workbench.accent_warning", T("role.warn.text")),
    ("workbench.accent_danger", T("role.danger.text")),
    ("workbench.accent_info", T("role.info.text")),
    // Editor.
    ("editor.background", T("editor.background")),
    (
        "editor.background_focused",
        mix("editor.background", "text.primary", 4),
    ),
    ("editor.foreground", T("editor.foreground")),
    ("editor.muted", T("text.muted")),
    ("editor.caret", T("editor.cursor")),
    // Use the text-selection fill rather than the quieter selected-tab tone.
    ("editor.selection", T("state.text-selection")),
    ("editor.current_line", T("editor.line-highlight")),
    ("editor.search_match", T("editor.search-match")),
    (
        "editor.current_search_match",
        T("editor.search-match-active"),
    ),
    ("editor.gutter_background", T("editor.background")),
    (
        "editor.gutter_background_focused",
        mix("editor.background", "text.primary", 4),
    ),
    ("editor.gutter_foreground", T("editor.line-number")),
    ("editor.gutter_separator", T("editor.indent-guide")),
    ("editor.scrollbar_track", T("chrome.scrollbar-track")),
    ("editor.scrollbar_thumb", T("chrome.scrollbar-thumb")),
    (
        "editor.scrollbar_thumb_hover",
        T("chrome.scrollbar-thumb-hover"),
    ),
    (
        "editor.active_tab_background",
        T("chrome.tab-active-background"),
    ),
    ("editor.ime_preedit", T("editor.word-highlight")),
    ("editor.markup_heading", T("syntax.markup-heading")),
    ("editor.markup_bold", Rule("Markup bold")),
    ("editor.markup_italic", Rule("Markup italic")),
    ("editor.markup_code", T("syntax.markup-code")),
    ("editor.markup_list", Rule("Markup list")),
    ("editor.markup_quote", T("syntax.markup-quote")),
    // Window chrome.
    ("chrome.titlebar_background", T("surface.well")),
    ("chrome.sidebar_background", T("surface.well")),
    ("chrome.panel_background", T("chrome.pane-background")),
    ("chrome.panel_border", T("border.hairline")),
    // Pane bodies share the terminal focus treatment, including Markdown and Inspector.
    ("chrome.pane_background", T("terminal.background")),
    (
        "chrome.pane_focused_background",
        mix("terminal.background", "text.primary", 4),
    ),
    ("chrome.pane_border", T("chrome.pane-divider")),
    ("chrome.scrim", T("chrome.overlay-scrim")),
    ("chrome.drawer_background", T("surface.well")),
    ("chrome.drawer_foreground", T("chrome.menu-foreground")),
    ("chrome.drawer_border", T("chrome.popover-border")),
    ("chrome.popover_background", T("chrome.popover-background")),
    ("chrome.popover_foreground", T("chrome.menu-foreground")),
    ("chrome.popover_border", T("chrome.popover-border")),
    ("chrome.divider", T("chrome.pane-divider")),
    ("chrome.divider_hover", T("control.button-hover-border")),
    ("chrome.divider_active", T("chrome.pane-divider-active")),
    (
        "chrome.tab_active_background",
        T("chrome.tab-active-background"),
    ),
    (
        "chrome.tab_active_foreground",
        T("chrome.tab-active-foreground"),
    ),
    ("chrome.tab_active_border", T("chrome.tab-active-border")),
    (
        "chrome.tab_inactive_background",
        T("chrome.tab-inactive-background"),
    ),
    (
        "chrome.tab_inactive_foreground",
        T("chrome.tab-inactive-foreground"),
    ),
    ("chrome.tab_hover_background", T("surface.panel")),
    (
        "chrome.tab_pressed_background",
        T("chrome.tab-pressed-background"),
    ),
    ("chrome.tab_drop_indicator", T("brand.default")),
    ("chrome.tab_drag_preview_background", T("surface.card")),
    ("chrome.tab_drag_preview_border", T("border.strong")),
    ("chrome.status_background", T("surface.well")),
    ("chrome.status_foreground", T("chrome.statusbar-foreground")),
    ("chrome.status_border", T("chrome.statusbar-border")),
    (
        "chrome.status_item_hover_background",
        T("state.surface-hover"),
    ),
    ("chrome.status_item_hover_foreground", T("text.primary")),
    (
        "chrome.status_mode_background",
        T("chrome.statusbar-mode-background"),
    ),
    (
        "chrome.status_mode_foreground",
        T("chrome.statusbar-mode-foreground"),
    ),
    (
        "chrome.status_mode_border",
        T("chrome.statusbar-mode-border"),
    ),
    ("chrome.menu_background", T("chrome.menu-background")),
    ("chrome.menu_foreground", T("chrome.menu-foreground")),
    ("chrome.menu_border", T("chrome.menu-border")),
    (
        "chrome.menu_hover_background",
        T("chrome.menu-item-hover-background"),
    ),
    ("chrome.dialog_background", T("chrome.dialog-background")),
    ("chrome.dialog_foreground", T("text.primary")),
    ("chrome.dialog_border", T("chrome.dialog-border")),
    ("chrome.tooltip_background", T("surface.panel")),
    ("chrome.tooltip_foreground", T("chrome.tooltip-foreground")),
    ("chrome.tooltip_border", T("neutral.rim")),
    ("chrome.toast_background", T("chrome.toast-background")),
    ("chrome.toast_foreground", T("text.primary")),
    ("chrome.toast_border", T("chrome.toast-border")),
    ("chrome.scrollbar_track", T("chrome.scrollbar-track")),
    ("chrome.scrollbar_thumb", T("chrome.scrollbar-thumb")),
    (
        "chrome.scrollbar_thumb_hover",
        T("chrome.scrollbar-thumb-hover"),
    ),
    (
        "chrome.scrollbar_thumb_active",
        T("chrome.scrollbar-thumb-active"),
    ),
    ("chrome.shadow_drawer", Alpha("chrome.overlay-scrim", 107)),
    ("chrome.shadow_popover", Alpha("chrome.overlay-scrim", 128)),
    ("chrome.shadow_dialog", Alpha("chrome.overlay-scrim", 158)),
    ("chrome.shadow_toast", Alpha("chrome.overlay-scrim", 122)),
    ("chrome.shadow_tooltip", Alpha("chrome.overlay-scrim", 97)),
    // Controls.
    ("controls.input_background", T("control.input-background")),
    ("controls.input_foreground", T("control.input-foreground")),
    ("controls.input_placeholder", T("control.input-placeholder")),
    ("controls.input_border", T("control.input-border")),
    (
        "controls.input_border_hover",
        T("control.input-border-hover"),
    ),
    (
        "controls.input_border_focused",
        T("control.input-border-focused"),
    ),
    ("controls.button_background", T("control.button-background")),
    ("controls.button_foreground", T("control.button-foreground")),
    ("controls.button_border", T("control.button-border")),
    (
        "controls.button_hover_background",
        T("control.button-hover-background"),
    ),
    (
        "controls.button_hover_border",
        T("control.button-hover-border"),
    ),
    (
        "controls.button_pressed_background",
        T("control.button-pressed-background"),
    ),
    (
        "controls.button_pressed_border",
        T("control.button-pressed-border"),
    ),
    ("controls.button_primary_background", T("role.primary.fill")),
    (
        "controls.button_primary_foreground",
        T("role.primary.on-fill"),
    ),
    ("controls.button_primary_border", T("role.primary.fill")),
    (
        "controls.button_primary_hover_background",
        Bright("role.primary.fill"),
    ),
    (
        "controls.button_primary_hover_foreground",
        T("role.primary.on-fill"),
    ),
    (
        "controls.button_primary_hover_border",
        Bright("role.primary.fill"),
    ),
    (
        "controls.button_primary_pressed_background",
        T("role.primary.fill"),
    ),
    (
        "controls.button_primary_pressed_foreground",
        T("role.primary.on-fill"),
    ),
    (
        "controls.button_primary_pressed_border",
        T("role.primary.outline"),
    ),
    ("controls.button_danger_background", T("role.danger.tint")),
    (
        "controls.button_danger_foreground",
        T("role.danger.on-tint"),
    ),
    (
        "controls.button_danger_border",
        T("role.danger.tint-border"),
    ),
    (
        "controls.button_danger_hover_background",
        T("role.danger.tint"),
    ),
    (
        "controls.button_danger_hover_foreground",
        T("role.danger.on-tint"),
    ),
    (
        "controls.button_danger_hover_border",
        T("role.danger.outline"),
    ),
    (
        "controls.button_danger_pressed_background",
        T("role.danger.tint"),
    ),
    (
        "controls.button_danger_pressed_foreground",
        T("role.danger.on-tint"),
    ),
    (
        "controls.button_danger_pressed_border",
        T("role.danger.fill"),
    ),
    (
        "controls.button_selected_background",
        T("control.button-selected-background"),
    ),
    (
        "controls.button_selected_foreground",
        T("control.button-selected-foreground"),
    ),
    ("controls.button_selected_border", T("brand.default")),
    (
        "controls.button_selected_hover_background",
        mix("control.button-selected-background", "brand.default", 10),
    ),
    (
        "controls.button_selected_hover_foreground",
        T("text.primary"),
    ),
    ("controls.button_selected_hover_border", T("brand.default")),
    (
        "controls.button_selected_pressed_background",
        T("brand.tint"),
    ),
    (
        "controls.button_selected_pressed_foreground",
        T("control.button-selected-foreground"),
    ),
    (
        "controls.button_selected_pressed_border",
        T("brand.default"),
    ),
    (
        "controls.disabled_background",
        T("control.button-disabled-background"),
    ),
    (
        "controls.disabled_foreground",
        T("control.button-disabled-foreground"),
    ),
    (
        "controls.disabled_border",
        T("control.button-disabled-border"),
    ),
    (
        "controls.segmented_track_background",
        T("control.segmented-track-background"),
    ),
    (
        "controls.segmented_track_border",
        T("control.segmented-track-border"),
    ),
    (
        "controls.segmented_inactive_foreground",
        T("control.segmented-inactive-foreground"),
    ),
    (
        "controls.segmented_active_background",
        T("control.segmented-active-background"),
    ),
    (
        "controls.segmented_active_foreground",
        T("control.segmented-active-foreground"),
    ),
    ("controls.segmented_active_border", T("brand.default")),
    (
        "controls.segmented_active_hover_background",
        mix("control.segmented-active-background", "brand.default", 10),
    ),
    (
        "controls.segmented_active_hover_foreground",
        T("text.primary"),
    ),
    ("controls.segmented_active_hover_border", T("brand.default")),
    (
        "controls.segmented_active_pressed_background",
        T("brand.tint"),
    ),
    (
        "controls.segmented_active_pressed_foreground",
        T("control.segmented-active-foreground"),
    ),
    (
        "controls.segmented_active_pressed_border",
        T("brand.default"),
    ),
    (
        "controls.checkbox_background",
        T("control.input-background"),
    ),
    ("controls.checkbox_border", T("control.input-border")),
    ("controls.checkbox_checked_background", T("brand.default")),
    ("controls.checkbox_checked_foreground", T("brand.on-brand")),
    ("controls.checkbox_checked_border", T("brand.default")),
    // Interaction state.
    ("state.hover", T("state.surface-hover")),
    ("state.active", T("state.surface-active")),
    ("state.selected", T("state.surface-selected")),
    ("state.on_hover", T("text.primary")),
    ("state.on_active", T("text.primary")),
    ("state.on_selected", T("text.primary")),
    ("state.border_default", T("border.default")),
    ("state.border_strong", T("border.strong")),
    ("state.focus_ring", T("state.focus-ring")),
    ("state.focus_halo", T("state.focus-halo")),
    (
        "state.disabled_foreground",
        T("control.button-disabled-foreground"),
    ),
    (
        "state.disabled_background",
        T("control.button-disabled-background"),
    ),
    ("state.disabled_border", T("control.button-disabled-border")),
    ("state.link", T("state.link")),
    ("state.link_hover", Bright("state.link")),
    ("state.text_selection", T("state.text-selection")),
    ("state.text_on_selection", T("text.primary")),
    // Diagnostics.
    (
        "diagnostics.error_foreground",
        T("diagnostic.error-foreground"),
    ),
    (
        "diagnostics.error_background",
        T("diagnostic.error-background"),
    ),
    (
        "diagnostics.warning_foreground",
        T("diagnostic.warning-foreground"),
    ),
    (
        "diagnostics.warning_background",
        T("diagnostic.warning-background"),
    ),
    (
        "diagnostics.info_foreground",
        T("diagnostic.info-foreground"),
    ),
    (
        "diagnostics.info_background",
        T("diagnostic.info-background"),
    ),
    (
        "diagnostics.hint_foreground",
        T("diagnostic.hint-foreground"),
    ),
    (
        "diagnostics.hint_background",
        T("diagnostic.hint-background"),
    ),
    // Source control.
    ("vcs.added_foreground", T("vcs.added-foreground")),
    ("vcs.added_background", T("vcs.added-background")),
    ("vcs.added_gutter", T("vcs.added-foreground")),
    ("vcs.removed_foreground", T("vcs.removed-foreground")),
    ("vcs.removed_background", T("vcs.removed-background")),
    ("vcs.removed_gutter", T("vcs.removed-foreground")),
    ("vcs.modified_foreground", T("vcs.modified-foreground")),
    ("vcs.modified_background", T("vcs.modified-background")),
    ("vcs.modified_gutter", T("vcs.modified-foreground")),
    ("vcs.conflict_foreground", T("vcs.conflict-foreground")),
    ("vcs.conflict_background", Tint("vcs.conflict-foreground")),
    ("vcs.conflict_gutter", T("vcs.conflict-foreground")),
    ("vcs.staged", T("vcs.added-foreground")),
    ("vcs.untracked", T("vcs.untracked")),
    ("vcs.ignored", T("text.muted")),
    ("vcs.renamed", T("vcs.renamed")),
    // Agents.
    ("agent.thinking_background", T("agent.thinking-background")),
    ("agent.thinking_border", T("agent.thinking-border")),
    ("agent.thinking_foreground", T("agent.thinking-foreground")),
    ("agent.thinking_label", T("agent.thinking-label")),
    ("agent.user_background", T("agent.message-user-background")),
    ("agent.user_foreground", T("text.primary")),
    ("agent.assistant_foreground", T("text.primary")),
    ("agent.assistant_label", T("agent.message-assistant-label")),
    ("agent.tool_background", T("agent.tool-background")),
    ("agent.tool_border", T("agent.tool-border")),
    ("agent.tool_name", T("agent.tool-name")),
    ("agent.tool_result", T("agent.tool-result")),
    ("agent.gate_background", T("agent.gate-background")),
    ("agent.gate_border", T("agent.gate-border")),
    ("agent.gate_label", T("agent.gate-label")),
    ("agent.plan_done", T("agent.plan-done")),
    ("agent.plan_active", T("agent.plan-active")),
    ("agent.plan_blocked", T("agent.plan-blocked")),
    ("agent.plan_queued", T("agent.plan-queued")),
];

/// Recipe for one role path, if [`ROLE_MAP`] has it.
pub fn recipe_for(role: &str) -> Option<Recipe> {
    ROLE_MAP
        .iter()
        .find(|(path, _)| *path == role)
        .map(|(_, recipe)| *recipe)
}

fn build_theme(palette: UltraPalette) -> Result<ThemeSpec, String> {
    let tokens = palette.tokens();
    let mut root = serde_json::Map::new();
    root.insert("schema_version".into(), THEME_SCHEMA_VERSION.into());
    root.insert("name".into(), palette.theme_name().into());
    let mut ansi = vec![serde_json::Value::Null; 8];
    let mut brights = vec![serde_json::Value::Null; 8];
    for (path, recipe) in ROLE_MAP {
        let value: serde_json::Value = recipe
            .evaluate(tokens)
            .map_err(|error| format!("{path}: {error}"))?
            .hex_rgb()
            .into();
        let (group, field) = path.split_once('.').unwrap_or(("", path));
        match group {
            "" => {
                root.insert(field.into(), value);
            }
            "ansi" | "brights" => {
                let index: usize = field
                    .parse()
                    .map_err(|_| format!("{path}: bad ANSI index"))?;
                let slots = if group == "ansi" {
                    &mut ansi
                } else {
                    &mut brights
                };
                *slots
                    .get_mut(index)
                    .ok_or_else(|| format!("{path}: ANSI index out of range"))? = value;
            }
            _ => {
                root.entry(group)
                    .or_insert_with(|| serde_json::Value::Object(Default::default()))
                    .as_object_mut()
                    .ok_or_else(|| format!("{group} is not a group"))?
                    .insert(field.into(), value);
            }
        }
    }
    root.insert("ansi".into(), ansi.into());
    root.insert("brights".into(), brights.into());
    let spec: ThemeSpec = serde_json::from_value(serde_json::Value::Object(root))
        .map_err(|error| error.to_string())?;
    spec.validate().map_err(|error| error.to_string())?;
    Ok(spec)
}
