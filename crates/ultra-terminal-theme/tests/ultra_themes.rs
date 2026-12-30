#![cfg(feature = "ultra-themes")]
//! The Ultra themes are built from the pinned `ultra-design-tokens` release
//! and must keep its rules. These tests are the contract:
//!
//! * the embedded exports are the pinned release, for all three palettes;
//! * every colour the Ultra themes resolve to comes from a token (or a
//!   TextMate rule) through the recipe [`ROLE_MAP`] declares for that role,
//!   and the table covers every role, so nothing falls back to ad-hoc
//!   derivation;
//! * the design system's rules hold: role hues, the area rule, the absence of
//!   outside colours, and the contrast targets each palette publishes in
//!   `CONTRAST.md`;
//! * syntax highlighting follows the exported TextMate rules: every Ultra
//!   theme carries them, every rule colour is a palette token, every syntax
//!   token is reachable through a rule, and every `syntax.*-style` token is
//!   honoured by a rule of that colour.

use std::collections::{BTreeMap, BTreeSet};

use ultra_terminal_theme::{
    ROLE_MAP, Recipe, ResolvedTheme, Rgba, ThemeLibrary, TokenFontStyle,
    ULTRA_DESIGN_TOKENS_VERSION, ULTRA_HUES, UltraPalette, UltraTokens, contrast_ratio, recipe_for,
};

const PACKAGE_JSON: &str = include_str!("../../../vendor/ultra-design-tokens/package.json");
const CONTRAST_MD: &str = include_str!("../../../vendor/ultra-design-tokens/CONTRAST.md");

// ---------------------------------------------------------------------------
// Pinning and coverage
// ---------------------------------------------------------------------------

#[test]
fn embedded_exports_are_the_pinned_release() {
    let package: serde_json::Value = serde_json::from_str(PACKAGE_JSON).unwrap();
    assert_eq!(
        package["version"], ULTRA_DESIGN_TOKENS_VERSION,
        "vendor/ultra-design-tokens is not the pinned release; bump \
         ULTRA_DESIGN_TOKENS_VERSION together with the submodule"
    );
    for palette in UltraPalette::ALL {
        let tokens = palette.tokens();
        assert_eq!(tokens.version, ULTRA_DESIGN_TOKENS_VERSION, "{palette:?}");
        assert_eq!(tokens.palette, palette.id(), "{palette:?}");
        assert_eq!(tokens.name, palette.theme_name(), "{palette:?}");
        assert_eq!(tokens.kind, "dark", "{palette:?}");
    }
}

#[test]
fn every_palette_exports_the_same_token_names() {
    let names = |palette: UltraPalette| {
        palette
            .tokens()
            .colors()
            .map(|(key, _)| key.to_owned())
            .collect::<BTreeSet<_>>()
    };
    let dusk = names(UltraPalette::Dusk);
    assert!(dusk.len() > 300, "suspiciously small export");
    for palette in [UltraPalette::Vivid, UltraPalette::Broadcast] {
        assert_eq!(names(palette), dusk, "{palette:?}");
    }
}

#[test]
fn the_three_ultra_themes_are_builtins_and_dusk_is_the_default() {
    let library = ThemeLibrary::builtins();
    let names: Vec<_> = library.names().collect();
    for palette in UltraPalette::ALL {
        assert!(names.contains(&palette.theme_name()), "{palette:?}");
        assert_eq!(
            library.resolve(palette.theme_name()),
            Some(palette.theme().resolve())
        );
    }
    assert_eq!(ultra_terminal_theme::DEFAULT_THEME_NAME, "Ultra Dusk");
    assert_eq!(ultra_terminal_theme::builtin_themes()[0].name, "Ultra Dusk");
}

#[test]
fn role_map_names_each_role_once_and_only_real_tokens() {
    let mut seen = BTreeSet::new();
    for (path, recipe) in ROLE_MAP {
        assert!(seen.insert(*path), "{path} appears twice in ROLE_MAP");
        for palette in UltraPalette::ALL {
            for key in recipe.inputs() {
                assert!(
                    palette.tokens().get(key).is_some(),
                    "{path}: {key} is not a {} token",
                    palette.id()
                );
            }
            recipe
                .evaluate(palette.tokens())
                .unwrap_or_else(|error| panic!("{path} in {}: {error}", palette.id()));
        }
    }
}

/// Every role the theme model can hold is authored from tokens: a fully
/// normalized Ultra theme is identical to the theme as built, so no role was
/// left for the generic derivation to invent.
#[test]
fn role_map_covers_every_theme_role() {
    for palette in UltraPalette::ALL {
        let theme = palette.theme();
        let built = serde_json::to_value(&theme).unwrap();
        let normalized = serde_json::to_value(theme.normalized()).unwrap();
        assert_eq!(
            built,
            normalized,
            "{}: a role has no ROLE_MAP recipe and was derived instead",
            palette.theme_name()
        );

        let resolved = theme.resolve();
        let mapped: BTreeSet<_> = ROLE_MAP.iter().map(|(path, _)| *path).collect();
        for (path, _) in resolved.named_colors() {
            assert!(
                mapped.contains(path.as_str()) || mirror_source(&path).is_some(),
                "{}: resolved role {path} has no recipe",
                palette.theme_name()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Provenance: every colour comes from the tokens
// ---------------------------------------------------------------------------

/// Roles that mirror another role rather than having a recipe of their own.
fn mirror_source(path: &str) -> Option<&'static str> {
    Some(match path {
        "workbench.tab_active_bg" => "chrome.tab_active_background",
        "workbench.tab_inactive_bg" => "chrome.tab_inactive_background",
        "workbench.tab_inactive_text" => "chrome.tab_inactive_foreground",
        "workbench.status_bg" => "chrome.status_background",
        "workbench.toast_bg" => "chrome.toast_background",
        "workbench.toast_text" => "chrome.toast_foreground",
        "editor.syntax.plain" => "foreground",
        "editor.syntax.keyword" => "syntax_keyword",
        "editor.syntax.string" => "syntax_string",
        "editor.syntax.comment" => "syntax_comment",
        "editor.syntax.function" => "syntax_function",
        "editor.syntax.type" => "syntax_type",
        "editor.syntax.number" => "syntax_number",
        "editor.syntax.punctuation" => "syntax_punctuation",
        _ => return None,
    })
}

/// Colours exported verbatim by a palette: every colour token and every
/// TextMate rule foreground.
fn exported_colors(tokens: &UltraTokens) -> BTreeSet<Rgba> {
    tokens
        .colors()
        .map(|(_, color)| color)
        .chain(tokens.rules().map(|(_, color)| color))
        .collect()
}

#[test]
fn every_ultra_color_is_its_recipe_over_the_tokens() {
    for palette in UltraPalette::ALL {
        let tokens = palette.tokens();
        let exported = exported_colors(tokens);
        let resolved = palette.theme().resolve();
        let by_path: BTreeMap<_, _> = resolved.named_colors().into_iter().collect();
        for (path, color) in &by_path {
            let recipe_path = mirror_source(path).unwrap_or(path.as_str());
            let recipe = recipe_for(recipe_path)
                .unwrap_or_else(|| panic!("{path} has no recipe in ROLE_MAP"));
            let expected = recipe.evaluate(tokens).unwrap();
            assert_eq!(
                *color,
                expected,
                "{}: {path} is {} but its recipe {recipe:?} gives {}",
                palette.theme_name(),
                color.hex_rgb(),
                expected.hex_rgb()
            );
            if matches!(recipe, Recipe::Token(_) | Recipe::Rule(_)) {
                assert!(exported.contains(color), "{path}");
            }
        }
    }
}

/// Derivations are the exception, and every one of them is a small, named
/// step from a token: a <= 10% mix toward another token (a state layer), a
/// token at another alpha, or another tier of the same accent hue.
#[test]
fn derived_roles_are_small_documented_steps_from_tokens() {
    for (path, recipe) in ROLE_MAP {
        match *recipe {
            Recipe::Token(_) | Recipe::Rule(_) | Recipe::Bright(_) | Recipe::Tint(_) => {}
            Recipe::Mix { percent, .. } => {
                assert!(
                    (1..=10).contains(&percent),
                    "{path}: a {percent}% mix is a new colour, not a state layer"
                );
            }
            Recipe::Alpha(key, alpha) => {
                assert_eq!(
                    key, "chrome.overlay-scrim",
                    "{path}: only shadows use Alpha"
                );
                assert!(alpha > 0 && alpha < u8::MAX, "{path}");
            }
        }
    }
}

#[test]
fn contrast_anchors_are_the_themes_own_extremes() {
    for palette in UltraPalette::ALL {
        let resolved = palette.theme().resolve();
        let exported = exported_colors(palette.tokens());
        assert!(exported.contains(&resolved.contrast_light), "{palette:?}");
        assert!(exported.contains(&resolved.contrast_dark), "{palette:?}");
        assert_eq!(
            resolved.contrast_dark,
            palette.tokens().get("neutral.bedrock").unwrap(),
            "{palette:?}: the darkest ink should be bedrock"
        );
    }
}

/// No pure black or pure white sneaks in unless the palette itself exports
/// it. (Shadows and the scrim are black at an alpha, as the export's
/// `chrome.overlay-scrim` is.)
#[test]
fn no_outside_black_or_white() {
    for palette in UltraPalette::ALL {
        let exported = exported_colors(palette.tokens());
        for (path, color) in palette.theme().resolve().named_colors() {
            for outside in [Rgba::BLACK, Rgba::WHITE] {
                if color == outside {
                    assert!(exported.contains(&outside), "{palette:?}: {path}");
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Rules: role hues
// ---------------------------------------------------------------------------

/// The README's role-hue table for Vivid and Broadcast.
const ROLE_HUES: [(&str, &str); 8] = [
    ("primary", "orchid"),
    ("secondary", "cobalt"),
    ("info", "azure"),
    ("tool", "jade"),
    ("confirm", "fern"),
    ("warn", "brass"),
    ("agent", "copper"),
    ("danger", "ember"),
];

fn role_hue(tokens: &UltraTokens, role: &str) -> &'static str {
    let fill = tokens.get(&format!("role.{role}.fill")).unwrap();
    tokens
        .hue_of(fill)
        .unwrap_or_else(|| panic!("role.{role}.fill is not an accent in {}", tokens.palette))
}

#[test]
fn vivid_and_broadcast_role_hues_match_the_design_system() {
    for palette in [UltraPalette::Vivid, UltraPalette::Broadcast] {
        let tokens = palette.tokens();
        for (role, hue) in ROLE_HUES {
            assert_eq!(role_hue(tokens, role), hue, "{palette:?} role {role}");
        }
        assert_eq!(
            tokens.hue_of(tokens.get("brand.default").unwrap()),
            Some("orchid")
        );
        let resolved = palette.theme().resolve();
        assert_eq!(
            tokens.hue_of(resolved.state.link),
            Some("glacier"),
            "{palette:?}: links are glacier"
        );
    }
}

/// App roles keep the semantic hue of the design-system role they stand for,
/// in every palette (Dusk assigns its own hues to roles, so this checks
/// against each palette's `role.*` tokens rather than a fixed table).
#[test]
fn app_roles_keep_their_semantic_hue() {
    let semantics: &[(&str, &str)] = &[
        ("workbench.accent_success", "confirm"),
        ("workbench.accent_warning", "warn"),
        ("workbench.accent_danger", "danger"),
        ("workbench.accent_info", "info"),
        ("controls.button_primary_background", "primary"),
        ("controls.button_primary_hover_background", "primary"),
        ("controls.button_danger_foreground", "danger"),
        ("controls.button_danger_border", "danger"),
        ("controls.button_danger_hover_border", "danger"),
        ("controls.button_danger_pressed_border", "danger"),
        ("diagnostics.error_foreground", "danger"),
        ("diagnostics.warning_foreground", "warn"),
        ("vcs.removed_foreground", "danger"),
        ("vcs.added_foreground", "confirm"),
        ("agent.plan_done", "confirm"),
    ];
    for palette in UltraPalette::ALL {
        let tokens = palette.tokens();
        let colors: BTreeMap<_, _> = palette
            .theme()
            .resolve()
            .named_colors()
            .into_iter()
            .collect();
        for (path, role) in semantics {
            let hue = role_hue(tokens, role);
            let mut family = tokens.hue_family(hue);
            family.extend(
                ["fill", "on-tint", "text", "tint", "tint-border", "outline"]
                    .iter()
                    .filter_map(|field| tokens.get(&format!("role.{role}.{field}"))),
            );
            let color = colors[*path];
            let anchor = tokens.get(&format!("accent.{hue}.vivid")).unwrap();
            let drift = hue_distance(color, anchor);
            assert!(
                family.contains(&color) || (chroma(color) > 0.03 && drift <= 15.0),
                "{}: {path} ({}) left the {role} hue ({hue}, {drift:.1}° away)",
                palette.theme_name(),
                color.hex_rgb()
            );
        }
        // Focus and brand indicators are the brand colour.
        let brand = tokens.get("brand.default").unwrap();
        for path in [
            "workbench.accent_primary",
            "controls.input_border_focused",
            "controls.checkbox_checked_background",
            "controls.segmented_active_border",
            "controls.button_selected_border",
            "chrome.tab_drop_indicator",
        ] {
            assert_eq!(colors[path], brand, "{}: {path}", palette.theme_name());
        }
    }
}

/// OKLab of an sRGB colour.
fn oklab(color: Rgba) -> [f32; 3] {
    let linear = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(color.r), linear(color.g), linear(color.b));
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn chroma(color: Rgba) -> f32 {
    let [_, a, b] = oklab(color);
    a.hypot(b)
}

/// Angular distance between two colours' OKLCH hues, in degrees.
fn hue_distance(left: Rgba, right: Rgba) -> f32 {
    let hue = |color| {
        let [_, a, b] = oklab(color);
        b.atan2(a).to_degrees()
    };
    let delta = (hue(left) - hue(right)).abs() % 360.0;
    delta.min(360.0 - delta)
}

// ---------------------------------------------------------------------------
// Rules: area rule
// ---------------------------------------------------------------------------

/// Roles that paint a small element (under ~60px: a button, a checkbox) and
/// so may use a full accent as a fill. The app keeps these elements small;
/// see the app's metrics test.
const SMALL_FILL_ROLES: [&str; 4] = [
    "controls.button_primary_background",
    "controls.button_primary_hover_background",
    "controls.button_primary_pressed_background",
    "controls.checkbox_checked_background",
];

fn is_area_role(path: &str) -> bool {
    let field = path.rsplit('.').next().unwrap_or(path);
    (field.contains("background")
        || field.starts_with("surface_")
        || matches!(
            path,
            "state.hover"
                | "state.active"
                | "state.selected"
                | "state.text_selection"
                | "state.focus_halo"
                | "selection"
                | "editor.selection"
                | "editor.current_line"
                | "editor.search_match"
                | "editor.current_search_match"
                | "editor.ime_preedit"
                | "chrome.scrim"
                | "chrome.scrollbar_track"
                | "editor.scrollbar_track"
        ))
        && !SMALL_FILL_ROLES.contains(&path)
}

/// Full accents go only on things thinner than about 60px. Large surfaces
/// use neutrals or a hue's tint (with accent text), never a vivid, bright or
/// text-tier accent.
#[test]
fn area_rule_keeps_full_accents_off_large_surfaces() {
    for palette in UltraPalette::ALL {
        let tokens = palette.tokens();
        let accents = tokens.full_accents();
        let resolved = palette.theme().resolve();
        let mut checked = 0;
        for (path, color) in resolved.named_colors() {
            if !is_area_role(&path) {
                continue;
            }
            checked += 1;
            assert!(
                !accents.contains(&color),
                "{}: {path} paints a large surface with the full accent {} \
                 (use the hue's tint)",
                palette.theme_name(),
                color.hex_rgb()
            );
        }
        assert!(checked > 60, "area-rule coverage collapsed ({checked})");
    }
}

/// Large accent-coloured surfaces are the hue's tint, never an ad-hoc mix:
/// any area role that belongs to an accent hue is that hue's tint or tint
/// border (or a role tint).
#[test]
fn tinted_surfaces_use_the_tint_tier() {
    for palette in UltraPalette::ALL {
        let tokens = palette.tokens();
        let tints: BTreeSet<Rgba> = ULTRA_HUES
            .iter()
            .flat_map(|hue| {
                ["tint", "tint-border"]
                    .iter()
                    .filter_map(move |tier| tokens.get(&format!("accent.{hue}.{tier}")))
            })
            .chain(
                tokens
                    .colors()
                    .filter(|(key, _)| key.ends_with(".tint") || key.ends_with(".tint-border"))
                    .map(|(_, color)| color),
            )
            .collect();
        let tokens_by_value: BTreeMap<Rgba, Vec<&str>> =
            tokens
                .colors()
                .fold(BTreeMap::new(), |mut map, (key, color)| {
                    map.entry(color).or_default().push(key);
                    map
                });
        for (path, color) in palette.theme().resolve().named_colors() {
            if !is_area_role(&path) {
                continue;
            }
            let recipe = recipe_for(mirror_source(&path).unwrap_or(&path)).unwrap();
            if let Recipe::Tint(_) = recipe {
                assert!(tints.contains(&color), "{path}");
            }
            // A surface the design system exports is fine as-is; anything the
            // app mixes itself must start from a neutral surface.
            if let Recipe::Mix { from, .. } = recipe {
                assert!(
                    from.starts_with("control.")
                        || from.starts_with("editor.background")
                        || from.starts_with("terminal.background"),
                    "{path}: mix must layer on a surface token, not {from}"
                );
            }
            assert!(
                tokens_by_value.contains_key(&color)
                    || matches!(recipe, Recipe::Mix { .. } | Recipe::Alpha(..)),
                "{path} ({}) is not an exported surface",
                color.hex_rgb()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Rules: contrast targets from CONTRAST.md
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Targets {
    text: f32,
    muted: f32,
    focus: f32,
    input_border: f32,
    disabled_window: (f32, f32),
    ansi_black: f32,
}

fn contrast_rows(palette: UltraPalette) -> BTreeMap<String, String> {
    let heading = format!("## {}", palette.theme_name());
    let section = CONTRAST_MD
        .split("\n## ")
        .find(|section| format!("## {section}").starts_with(&heading))
        .unwrap_or_else(|| panic!("CONTRAST.md has no {heading} section"));
    section
        .lines()
        .filter_map(|line| {
            let cells: Vec<_> = line
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            (cells.len() == 3 && cells[1].ends_with(":1") && !cells[0].is_empty())
                .then(|| (cells[0].to_owned(), cells[2].to_owned()))
        })
        .collect()
}

fn ratio(target: &str) -> f32 {
    target
        .split(":1")
        .next()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or_else(|| panic!("bad target {target:?}"))
}

fn targets(palette: UltraPalette) -> Targets {
    let rows = contrast_rows(palette);
    let get = |label: &str| {
        rows.get(label)
            .unwrap_or_else(|| panic!("CONTRAST.md {palette:?} has no row {label:?}"))
    };
    let window = get("button disabled fg on bg (window 2.6–3.4)");
    let (low, high) = window.split_once('–').expect("disabled window");
    Targets {
        text: ratio(get("subtext on panel")),
        muted: ratio(get("muted on panel")),
        focus: ratio(get("focus border (brand) on substrate")),
        input_border: ratio(get("input border on input")),
        disabled_window: (low.trim().parse().unwrap(), high.trim().parse().unwrap()),
        ansi_black: ratio(get("ANSI black on terminal background")),
    }
}

#[test]
fn contrast_targets_are_read_from_the_pinned_contrast_report() {
    let vivid = targets(UltraPalette::Vivid);
    assert_eq!(vivid.text, 4.5);
    assert_eq!(vivid.focus, 3.0);
    assert_eq!(vivid.disabled_window, (2.6, 3.4));
    let dusk = targets(UltraPalette::Dusk);
    assert!(
        dusk.muted < vivid.muted,
        "Dusk publishes a lower muted target"
    );
}

/// Pairs where a palette's own exported values miss the target. They are
/// the design system's to fix (`CONTRAST.md` already flags Dusk's engine
/// values as unchanged), so the app does not invent a replacement colour.
/// Each entry must still fall short: once the tokens are fixed upstream the
/// test fails until the entry is removed.
const KNOWN_UPSTREAM_SHORTFALLS: &[(&str, &str, &str)] = &[
    // https://github.com/ultradotdev/ultra-design-tokens/issues/1
    ("Ultra Dusk", "text", "editor fg on match"),
];

fn assert_pairs(name: &str, kind: &str, minimum: f32, pairs: &[(&str, Rgba, Rgba)]) {
    for (label, foreground, background) in pairs {
        let measured = contrast_ratio(*foreground, *background);
        if KNOWN_UPSTREAM_SHORTFALLS.contains(&(name, kind, label)) {
            assert!(
                measured + 0.005 < minimum,
                "{name}: {kind} {label} now meets {minimum}:1; remove it from \
                 KNOWN_UPSTREAM_SHORTFALLS"
            );
            continue;
        }
        assert!(
            measured + 0.005 >= minimum,
            "{name}: {kind} {label}: {} on {} is {measured:.2}:1, target {minimum}:1",
            foreground.hex_rgb(),
            background.hex_rgb()
        );
    }
}

fn text_pairs(r: &ResolvedTheme) -> Vec<(&'static str, Rgba, Rgba)> {
    let (w, c, ch, s, d, v, a, e) = (
        r.workbench,
        r.controls,
        r.chrome,
        r.state,
        r.diagnostics,
        r.vcs,
        r.agent,
        r.editor,
    );
    vec![
        ("text on base", w.text_primary, w.surface_base),
        ("text on panel", w.text_primary, w.surface_panel),
        ("text on raised", w.text_primary, w.surface_raised),
        ("secondary text on base", w.text_secondary, w.surface_base),
        ("terminal fg", r.foreground, r.background),
        ("terminal fg focused", r.foreground, r.background_focused),
        ("editor fg", e.foreground, e.background),
        ("editor fg focused", e.foreground, e.background_focused),
        ("editor fg on selection", e.foreground, e.selection),
        ("editor fg on current line", e.foreground, e.current_line),
        ("editor fg on match", e.foreground, e.current_search_match),
        ("input", c.input_foreground, c.input_background),
        ("button", c.button_foreground, c.button_background),
        (
            "button hover",
            c.button_foreground,
            c.button_hover_background,
        ),
        (
            "button pressed",
            c.button_foreground,
            c.button_pressed_background,
        ),
        (
            "primary",
            c.button_primary_foreground,
            c.button_primary_background,
        ),
        (
            "primary hover",
            c.button_primary_hover_foreground,
            c.button_primary_hover_background,
        ),
        (
            "primary pressed",
            c.button_primary_pressed_foreground,
            c.button_primary_pressed_background,
        ),
        (
            "danger",
            c.button_danger_foreground,
            c.button_danger_background,
        ),
        (
            "danger hover",
            c.button_danger_hover_foreground,
            c.button_danger_hover_background,
        ),
        (
            "danger pressed",
            c.button_danger_pressed_foreground,
            c.button_danger_pressed_background,
        ),
        (
            "selected",
            c.button_selected_foreground,
            c.button_selected_background,
        ),
        (
            "selected hover",
            c.button_selected_hover_foreground,
            c.button_selected_hover_background,
        ),
        (
            "selected pressed",
            c.button_selected_pressed_foreground,
            c.button_selected_pressed_background,
        ),
        (
            "segment idle",
            c.segmented_inactive_foreground,
            c.segmented_track_background,
        ),
        (
            "segment active",
            c.segmented_active_foreground,
            c.segmented_active_background,
        ),
        (
            "segment hover",
            c.segmented_active_hover_foreground,
            c.segmented_active_hover_background,
        ),
        (
            "segment pressed",
            c.segmented_active_pressed_foreground,
            c.segmented_active_pressed_background,
        ),
        (
            "checkbox",
            c.checkbox_checked_foreground,
            c.checkbox_checked_background,
        ),
        ("menu", ch.menu_foreground, ch.menu_background),
        ("menu hover", ch.menu_foreground, ch.menu_hover_background),
        ("popover", ch.popover_foreground, ch.popover_background),
        ("drawer", ch.drawer_foreground, ch.drawer_background),
        ("dialog", ch.dialog_foreground, ch.dialog_background),
        ("tooltip", ch.tooltip_foreground, ch.tooltip_background),
        ("toast", ch.toast_foreground, ch.toast_background),
        ("status", ch.status_foreground, ch.status_background),
        (
            "status hover",
            ch.status_item_hover_foreground,
            ch.status_item_hover_background,
        ),
        (
            "status mode",
            ch.status_mode_foreground,
            ch.status_mode_background,
        ),
        (
            "active tab",
            ch.tab_active_foreground,
            ch.tab_active_background,
        ),
        ("hover", s.on_hover, s.hover),
        ("active", s.on_active, s.active),
        ("selected row", s.on_selected, s.selected),
        ("text selection", s.text_on_selection, s.text_selection),
        ("link", s.link, w.surface_base),
        ("error", d.error_foreground, d.error_background),
        ("warning", d.warning_foreground, d.warning_background),
        ("info", d.info_foreground, d.info_background),
        ("hint", d.hint_foreground, d.hint_background),
        ("diff added", v.added_foreground, v.added_background),
        ("diff removed", v.removed_foreground, v.removed_background),
        (
            "diff modified",
            v.modified_foreground,
            v.modified_background,
        ),
        // Conflict and diff line backgrounds sit behind code.
        ("code on conflict line", e.foreground, v.conflict_background),
        ("code on added line", e.foreground, v.added_background),
        ("code on removed line", e.foreground, v.removed_background),
        ("code on modified line", e.foreground, v.modified_background),
        ("thinking", a.thinking_foreground, a.thinking_background),
        ("thinking label", a.thinking_label, a.thinking_background),
        ("user message", a.user_foreground, a.user_background),
        ("tool name", a.tool_name, a.tool_background),
        ("tool result", a.tool_result, a.tool_background),
        ("gate label", a.gate_label, a.gate_background),
        ("accent on base", w.accent_primary, w.surface_base),
        ("danger on base", w.accent_danger, w.surface_base),
        ("success on base", w.accent_success, w.surface_base),
        ("warning on base", w.accent_warning, w.surface_base),
        ("info on base", w.accent_info, w.surface_base),
    ]
}

fn muted_pairs(r: &ResolvedTheme) -> Vec<(&'static str, Rgba, Rgba)> {
    vec![
        (
            "muted on panel",
            r.workbench.text_muted,
            r.chrome.panel_background,
        ),
        (
            "muted on base",
            r.workbench.text_muted,
            r.workbench.surface_base,
        ),
        (
            "placeholder",
            r.controls.input_placeholder,
            r.controls.input_background,
        ),
        (
            "inactive tab",
            r.chrome.tab_inactive_foreground,
            r.chrome.tab_inactive_background,
        ),
        (
            "line numbers",
            r.editor.gutter_foreground,
            r.editor.gutter_background,
        ),
        ("queued plan", r.agent.plan_queued, r.workbench.surface_base),
    ]
}

fn focus_pairs(r: &ResolvedTheme) -> Vec<(&'static str, Rgba, Rgba)> {
    let c = r.controls;
    let ch = r.chrome;
    vec![
        (
            "focused input border",
            c.input_border_focused,
            c.input_background,
        ),
        (
            "active tab border",
            ch.tab_active_border,
            ch.tab_active_background,
        ),
        ("active divider", ch.divider_active, ch.pane_background),
        (
            "tab drop indicator",
            ch.tab_drop_indicator,
            ch.pane_background,
        ),
        (
            "selected button border",
            c.button_selected_border,
            c.button_selected_background,
        ),
        (
            "segment border on active",
            c.segmented_active_border,
            c.segmented_active_background,
        ),
        (
            "segment border on track",
            c.segmented_active_border,
            c.segmented_track_background,
        ),
        (
            "checkbox",
            c.checkbox_checked_background,
            c.checkbox_background,
        ),
        ("caret", r.editor.caret, r.editor.background),
        ("terminal cursor", r.cursor, r.background),
    ]
}

/// Structural borders the design system lifts to its input-border target.
fn structural_pairs(r: &ResolvedTheme) -> Vec<(&'static str, Rgba, Rgba)> {
    let c = r.controls;
    let ch = r.chrome;
    vec![
        ("input border", c.input_border, c.input_background),
        ("checkbox border", c.checkbox_border, c.checkbox_background),
        (
            "segment track border",
            c.segmented_track_border,
            c.segmented_track_background,
        ),
        ("scrollbar thumb", ch.scrollbar_thumb, ch.scrollbar_track),
        ("status border", ch.status_border, ch.status_background),
        ("pane divider", ch.divider, ch.pane_background),
        ("dialog border", ch.dialog_border, ch.dialog_background),
    ]
}

#[test]
fn ultra_themes_meet_their_published_contrast_targets() {
    for palette in UltraPalette::ALL {
        let name = palette.theme_name();
        let t = targets(palette);
        let r = palette.theme().resolve();
        assert_pairs(name, "text", t.text, &text_pairs(&r));
        assert_pairs(name, "muted text", t.muted, &muted_pairs(&r));
        assert_pairs(name, "focus indicator", t.focus, &focus_pairs(&r));
        assert_pairs(name, "input border", t.input_border, &structural_pairs(&r));
        assert_pairs(
            name,
            "terminal",
            t.ansi_black,
            &[("ANSI black", r.ansi[0], r.background)],
        );
        let (low, high) = t.disabled_window;
        let disabled = contrast_ratio(
            r.controls.disabled_foreground,
            r.controls.disabled_background,
        );
        assert!(
            (low - 0.005..=high + 0.005).contains(&disabled),
            "{name}: disabled ink is {disabled:.2}:1, outside {low}–{high}"
        );
    }
}

/// Interaction states stay distinguishable from one another.
#[test]
fn interaction_states_are_distinct() {
    for palette in UltraPalette::ALL {
        let c = palette.theme().resolve().controls;
        let name = palette.theme_name();
        for (label, values) in [
            (
                "segment",
                [
                    c.segmented_active_background,
                    c.segmented_active_hover_background,
                    c.segmented_active_pressed_background,
                ],
            ),
            (
                "selected button",
                [
                    c.button_selected_background,
                    c.button_selected_hover_background,
                    c.button_selected_pressed_background,
                ],
            ),
            (
                "button",
                [
                    c.button_background,
                    c.button_hover_background,
                    c.button_pressed_background,
                ],
            ),
        ] {
            assert_ne!(values[0], values[1], "{name}: {label} hover = active");
            assert_ne!(values[1], values[2], "{name}: {label} pressed = hover");
            assert_ne!(values[0], values[2], "{name}: {label} pressed = active");
        }
        assert_ne!(
            c.button_primary_background, c.button_primary_hover_background,
            "{name}"
        );
    }
}

/// Colour on colour is precomputed: text on a role's tint is that role's
/// `on-tint`, and text on a role's fill is its `on-fill` — never the role's
/// text or raw accent.
#[test]
fn text_on_role_surfaces_uses_the_precomputed_ink() {
    let mut checked = 0;
    for (path, recipe) in ROLE_MAP {
        let Some(stem) = path.strip_suffix("_background") else {
            continue;
        };
        let Recipe::Token(surface) = recipe else {
            continue;
        };
        let Some(role) = surface
            .strip_prefix("role.")
            .and_then(|rest| rest.strip_suffix(".tint").or(rest.strip_suffix(".fill")))
        else {
            continue;
        };
        let ink = if surface.ends_with(".tint") {
            "on-tint"
        } else {
            "on-fill"
        };
        let foreground = format!("{stem}_foreground");
        let Some(text) = recipe_for(&foreground) else {
            continue;
        };
        checked += 1;
        let expected = format!("role.{role}.{ink}");
        assert!(
            matches!(text, Recipe::Token(key) if key == expected),
            "{foreground} sits on {surface} and must use {expected}, not {text:?}"
        );
    }
    assert!(
        checked >= 5,
        "on-tint/on-fill coverage collapsed ({checked})"
    );
}

// ---------------------------------------------------------------------------
// Syntax highlighting rules
// ---------------------------------------------------------------------------

/// Places where a palette's `tokenColors` disagree with its own tokens. The
/// editor follows the rules; each entry must still disagree, so the test
/// fails once the design system reconciles them and the entry is removed.
const KNOWN_SYNTAX_RULE_DISAGREEMENTS: &[(&str, &str)] = &[
    // Dusk's Comment rule is #b0a0a5; `syntax.comment` is #a7979c.
    // https://github.com/ultradotdev/ultra-design-tokens/issues/2
    ("Ultra Dusk", "rule Comment colour is not a token"),
    ("Ultra Dusk", "syntax.comment is used by no rule"),
    ("Ultra Dusk", "syntax.comment-style has no rule"),
    // Every Invalid rule is bold; every `syntax.invalid-style` is underline.
    // https://github.com/ultradotdev/ultra-design-tokens/issues/3
    ("Ultra Dusk", "syntax.invalid-style has no rule"),
    ("Ultra Vivid", "syntax.invalid-style has no rule"),
    ("Ultra Broadcast", "syntax.invalid-style has no rule"),
];

fn syntax_rule_problems(palette: UltraPalette) -> Vec<String> {
    let tokens = palette.tokens();
    let rules = tokens.token_rules();
    let token_colors: BTreeSet<Rgba> = tokens.colors().map(|(_, color)| color).collect();
    let rule_colors: BTreeSet<Rgba> = rules.iter().filter_map(|rule| rule.foreground).collect();
    let mut problems = Vec::new();
    for rule in rules {
        if rule.foreground.is_none() && rule.font_style.is_none() {
            problems.push(format!("rule {} sets nothing", rule.name));
        }
        if let Some(color) = rule.foreground
            && !token_colors.contains(&color)
        {
            problems.push(format!("rule {} colour is not a token", rule.name));
        }
    }
    for (key, color) in tokens
        .colors()
        .filter(|(key, _)| key.starts_with("syntax."))
    {
        if !rule_colors.contains(&color) {
            problems.push(format!("{key} is used by no rule"));
        }
    }
    for (key, color) in tokens
        .colors()
        .filter(|(key, _)| key.starts_with("syntax."))
    {
        let Some(style) = tokens.style(&format!("{key}-style")) else {
            continue;
        };
        let wanted = TokenFontStyle::parse(style).unwrap();
        let honoured = rules.iter().any(|rule| {
            rule.foreground == Some(color)
                && rule.font_style.is_some_and(|font| {
                    (!wanted.bold || font.bold)
                        && (!wanted.italic || font.italic)
                        && (!wanted.underline || font.underline)
                        && (!wanted.strikethrough || font.strikethrough)
                })
        });
        if !honoured {
            problems.push(format!("{key}-style has no rule"));
        }
    }
    problems
}

#[test]
fn ultra_themes_carry_their_scope_rules() {
    for palette in UltraPalette::ALL {
        let editor = palette.theme().resolve().editor_palette();
        let rules = editor
            .syntax_rules
            .unwrap_or_else(|| panic!("{} has no syntax rules", palette.theme_name()));
        assert_eq!(rules, palette.syntax_rules());
        assert!(
            rules.rules().len() >= 40,
            "{}: only {} rules",
            palette.theme_name(),
            rules.rules().len()
        );
    }
    for theme in ultra_terminal_theme::builtin_themes() {
        if UltraPalette::from_theme_name(&theme.name).is_none() {
            assert!(
                theme.resolve().editor_palette().syntax_rules.is_none(),
                "{} follows its own syntax colours",
                theme.name
            );
        }
    }
}

#[test]
fn syntax_rules_cover_every_syntax_token() {
    for palette in UltraPalette::ALL {
        let name = palette.theme_name();
        let problems = syntax_rule_problems(palette);
        for (known_name, problem) in KNOWN_SYNTAX_RULE_DISAGREEMENTS {
            if *known_name == name {
                assert!(
                    problems.iter().any(|found| found == problem),
                    "{name}: \"{problem}\" is fixed upstream; remove it from \
                     KNOWN_SYNTAX_RULE_DISAGREEMENTS"
                );
            }
        }
        let unexpected: Vec<_> = problems
            .iter()
            .filter(|problem| !KNOWN_SYNTAX_RULE_DISAGREEMENTS.contains(&(name, problem.as_str())))
            .collect();
        assert!(unexpected.is_empty(), "{name}: {unexpected:#?}");
    }
}

#[test]
fn editor_selection_contrasts_with_both_canvases_and_the_caret_row() {
    for palette in UltraPalette::ALL {
        let editor = palette.theme().resolve().editor_palette();
        assert_eq!(
            Some(editor.selection),
            palette.tokens().get("state.text-selection")
        );
        for fill in [
            editor.background,
            editor.background_focused,
            editor.current_line,
        ] {
            assert!(
                contrast_ratio(editor.selection, fill) >= 1.45,
                "{palette:?}"
            );
        }
        assert!(
            contrast_ratio(editor.foreground, editor.selection) >= 4.5,
            "{palette:?}"
        );
    }
}

#[test]
fn ultra_tab_hover_and_tooltip_share_the_panel_tone() {
    for palette in UltraPalette::ALL {
        let tokens = palette.tokens();
        let ch = palette.theme().resolve().chrome;
        assert_eq!(Some(ch.tooltip_background), tokens.get("surface.panel"));
        assert_eq!(ch.tab_hover_background, ch.tooltip_background);
        assert_ne!(ch.tab_hover_background, ch.tab_active_background);
        assert_ne!(ch.tab_hover_background, ch.tab_inactive_background);
        assert_eq!(Some(ch.tooltip_border), tokens.get("neutral.rim"));
        assert!(contrast_ratio(ch.tooltip_foreground, ch.tooltip_background) >= 4.5);
    }
}

#[test]
fn ultra_pane_focus_matches_terminal_and_editor_in_both_states() {
    for palette in UltraPalette::ALL {
        let r = palette.theme().resolve();
        assert_ne!(r.background, r.background_focused);
        assert_eq!(r.chrome.pane_background, r.background);
        assert_eq!(r.chrome.pane_focused_background, r.background_focused);
        assert_eq!(r.editor.background, r.background);
        assert_eq!(r.editor.background_focused, r.background_focused);
        assert_eq!(r.editor.gutter_background, r.background);
        assert_eq!(r.editor.gutter_background_focused, r.background_focused);
    }
}
