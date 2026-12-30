use std::{collections::BTreeMap, env, fs, path::PathBuf};

use serde_json::{Value, json};
use ultra_terminal_theme::{Rgba, THEME_SCHEMA_VERSION, ThemeLibrary, parse_hex_color};

fn relative_luminance(color: Rgba) -> f64 {
    let channel = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

fn contrast(left: &str, right: &str) -> f64 {
    let left = relative_luminance(parse_hex_color(left).expect("valid report color"));
    let right = relative_luminance(parse_hex_color(right).expect("valid report color"));
    (left.max(right) + 0.05) / (left.min(right) + 0.05)
}

fn flatten_colors(prefix: &str, value: &Value, target: &mut BTreeMap<String, String>) {
    match value {
        Value::String(color) if parse_hex_color(color).is_some() => {
            target.insert(prefix.to_owned(), color.clone());
        }
        Value::Object(values) => {
            for (name, value) in values {
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                flatten_colors(&path, value, target);
            }
        }
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                flatten_colors(&format!("{prefix}[{index}]"), value, target);
            }
        }
        _ => {}
    }
}

fn contrast_record(name: &str, foreground: &str, background: &str, target: f64) -> Value {
    let ratio = contrast(foreground, background);
    json!({
        "name": name,
        "foreground": foreground,
        "background": background,
        "ratio": (ratio * 100.0).round() / 100.0,
        "target": target,
        "passes": ratio >= target,
    })
}

fn main() {
    let output = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("artifacts/theme/ultra-dusk-theme-report.json"));
    let library = ThemeLibrary::builtins();
    let source = library.get("Ultra Dusk").expect("Ultra Dusk built-in");
    let normalized = source.normalized();
    let resolved = normalized.resolve();
    let normalized_value = serde_json::to_value(&normalized).expect("serialize normalized theme");
    let mut flattened = BTreeMap::new();
    flatten_colors("", &normalized_value, &mut flattened);

    let mut by_color: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (path, color) in &flattened {
        by_color
            .entry(color.clone())
            .or_default()
            .push(path.clone());
    }
    by_color.retain(|_, paths| paths.len() > 1);

    let checks = vec![
        contrast_record(
            "workbench text",
            &resolved.workbench.text_primary.hex_rgb(),
            &resolved.workbench.surface_base.hex_rgb(),
            4.5,
        ),
        contrast_record(
            "input text",
            &resolved.controls.input_foreground.hex_rgb(),
            &resolved.controls.input_background.hex_rgb(),
            4.5,
        ),
        contrast_record(
            "button text",
            &resolved.controls.button_foreground.hex_rgb(),
            &resolved.controls.button_background.hex_rgb(),
            4.5,
        ),
        contrast_record(
            "selected button text",
            &resolved.controls.button_selected_foreground.hex_rgb(),
            &resolved.controls.button_selected_background.hex_rgb(),
            4.5,
        ),
        contrast_record(
            "focus boundary",
            &resolved.state.focus_ring.hex_rgb(),
            &resolved.controls.input_background.hex_rgb(),
            3.0,
        ),
        contrast_record(
            "selected control boundary",
            &resolved.controls.button_selected_border.hex_rgb(),
            &resolved.controls.button_selected_background.hex_rgb(),
            3.0,
        ),
        contrast_record(
            "scrollbar boundary",
            &resolved.editor.scrollbar_thumb.hex_rgb(),
            &resolved.editor.scrollbar_track.hex_rgb(),
            3.0,
        ),
        contrast_record(
            "drop indicator",
            &resolved.chrome.tab_drop_indicator.hex_rgb(),
            &resolved.chrome.pane_background.hex_rgb(),
            3.0,
        ),
    ];
    let all_contrast_checks_pass = checks.iter().all(|check| check["passes"] == true);

    let report = json!({
        "theme": "Ultra Dusk",
        "schema_version": THEME_SCHEMA_VERSION,
        "candidate_default_promoted": false,
        "provenance": "artifacts/ux-refresh/ultra-dusk-design-provenance.md",
        "authored": source,
        "resolved": normalized,
        "fallback_provenance": [],
        "missing_runtime_roles": [],
        "runtime_excluded_design_namespaces": ["broadcast.*"],
        "locally_overridden_colors": [],
        "duplicate_colors": by_color,
        "contrast": checks,
        "all_contrast_checks_pass": all_contrast_checks_pass,
    });

    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).expect("create report directory");
    }
    fs::write(&output, serde_json::to_vec_pretty(&report).unwrap()).expect("write report");
    println!("wrote {}", output.display());
}
