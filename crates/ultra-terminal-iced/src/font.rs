use std::fs;
use std::sync::{OnceLock, RwLock};

use fontdb::{Database, FaceInfo, Source, Style};
use iced::Font;

const NERD_FONT_FAMILIES: [&str; 6] = [
    "JetBrainsMono Nerd Font",
    "MesloLGS Nerd Font",
    "FiraCode Nerd Font",
    "SauceCodePro Nerd Font",
    "Hack Nerd Font",
    "CaskaydiaMono Nerd Font",
];

const FALLBACK_FONT_FAMILIES: [&str; 10] = [
    "JetBrains Mono",
    "SF Mono",
    "Menlo",
    "Monaco",
    "Cascadia Mono",
    "Fira Code",
    "IBM Plex Mono",
    "Hack",
    "Source Code Pro",
    "DejaVu Sans Mono",
];

static ACTIVE_FONT: OnceLock<RwLock<ActiveFont>> = OnceLock::new();

#[derive(Clone, Copy)]
struct ActiveFont {
    font: Font,
    metrics: FontMetrics,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetrics {
    pub advance_ratio: f32,
    pub line_ratio: f32,
    pub ascender_ratio: f32,
    pub descender_ratio: f32,
    pub baseline_ratio: f32,
}

impl Default for FontMetrics {
    fn default() -> Self {
        Self {
            advance_ratio: 0.6,
            line_ratio: 1.35,
            ascender_ratio: 0.8,
            descender_ratio: 0.2,
            baseline_ratio: 0.975,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LoadedFont {
    pub bytes: Option<Vec<u8>>,
    pub label: String,
    font: Font,
    metrics: FontMetrics,
}

pub fn load(configured: &str) -> LoadedFont {
    let requested = std::env::var("ULTRA_TERMINAL_FONT").unwrap_or_else(|_| configured.to_owned());
    let loaded = prepare_family(&requested).unwrap_or_else(|_| LoadedFont {
        bytes: None,
        label: "System monospace".into(),
        font: Font::MONOSPACE,
        metrics: FontMetrics::default(),
    });
    activate(&loaded);
    loaded
}

pub fn installed_monospaced_families() -> Vec<String> {
    let mut db = Database::new();
    db.load_system_fonts();
    let mut families = db
        .faces()
        .filter(|face| face.monospaced)
        .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
        .collect::<Vec<_>>();
    families.sort_by_key(|family| family.to_ascii_lowercase());
    families.dedup_by(|left, right| left.eq_ignore_ascii_case(right));
    families.insert(0, "Automatic".into());
    families
}

pub fn prepare_family(requested: &str) -> Result<LoadedFont, String> {
    let mut db = Database::new();
    db.load_system_fonts();
    let families = font_search_order(&db, &requested);

    for family in families {
        let mut candidates = db
            .faces()
            .filter(|face| face.monospaced)
            .filter(|face| face.families.iter().any(|(name, _)| name == &family))
            .collect::<Vec<_>>();
        candidates.sort_by_key(|face| face_rank(face));
        let Some(face) = candidates.first() else {
            continue;
        };
        let Some(bytes) = load_face_bytes(face) else {
            continue;
        };
        let metrics = measure_font(&bytes).unwrap_or_default();
        let family: &'static str = Box::leak(family.into_boxed_str());
        let font = Font::with_name(family);
        return Ok(LoadedFont {
            bytes: Some(bytes),
            label: format!("{family} ({})", face.post_script_name),
            font,
            metrics,
        });
    }

    if requested == "Automatic" {
        Ok(LoadedFont {
            bytes: None,
            label: "System monospace".into(),
            font: Font::MONOSPACE,
            metrics: FontMetrics::default(),
        })
    } else {
        Err(format!("Monospaced font {requested:?} is not installed"))
    }
}

pub fn activate(loaded: &LoadedFont) {
    let active = ActiveFont {
        font: loaded.font,
        metrics: loaded.metrics,
    };
    if let Some(lock) = ACTIVE_FONT.get() {
        *lock
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = active;
    } else {
        let _ = ACTIVE_FONT.set(RwLock::new(active));
    }
}

pub fn terminal_font() -> Font {
    ACTIVE_FONT
        .get()
        .map(|lock| {
            lock.read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .font
        })
        .unwrap_or(Font::MONOSPACE)
}

pub fn terminal_metrics() -> FontMetrics {
    ACTIVE_FONT
        .get()
        .map(|lock| {
            lock.read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .metrics
        })
        .unwrap_or_default()
}

fn font_search_order(db: &Database, requested: &str) -> Vec<String> {
    if requested != "Automatic" {
        return vec![requested.to_owned()];
    }
    let available = db
        .faces()
        .filter(|face| face.monospaced)
        .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
        .collect::<Vec<_>>();
    NERD_FONT_FAMILIES
        .into_iter()
        .chain(FALLBACK_FONT_FAMILIES)
        .filter(|family| available.iter().any(|candidate| candidate == family))
        .map(str::to_owned)
        .collect()
}

fn face_rank(face: &FaceInfo) -> (u8, u16, u8) {
    let style_penalty = if face.style == Style::Normal { 0 } else { 1 };
    let weight_penalty = face.weight.0.abs_diff(400);
    let regular_bonus = u8::from(
        !face
            .post_script_name
            .to_ascii_lowercase()
            .contains("regular"),
    );
    (style_penalty, weight_penalty, regular_bonus)
}

fn load_face_bytes(face: &FaceInfo) -> Option<Vec<u8>> {
    match &face.source {
        Source::File(path) => fs::read(path).ok(),
        Source::Binary(data) => Some(data.as_ref().as_ref().to_vec()),
        Source::SharedFile(_, data) => Some(data.as_ref().as_ref().to_vec()),
    }
}

fn measure_font(bytes: &[u8]) -> Option<FontMetrics> {
    let face = ttf_parser::Face::parse(bytes, 0).ok()?;
    let units = face.units_per_em() as f32;
    let glyph = face.glyph_index('M')?;
    let advance_ratio = face.glyph_hor_advance(glyph)? as f32 / units;
    let ascender_ratio = face.ascender() as f32 / units;
    let descender_ratio = -(face.descender() as f32) / units;
    let line_gap_ratio = face.line_gap() as f32 / units;
    let line_ratio = ascender_ratio + descender_ratio + line_gap_ratio;
    Some(FontMetrics {
        advance_ratio: advance_ratio.clamp(0.4, 1.0),
        line_ratio: line_ratio.clamp(1.1, 1.8),
        ascender_ratio: ascender_ratio.clamp(0.5, 1.4),
        descender_ratio: descender_ratio.clamp(0.1, 0.6),
        baseline_ratio: (line_gap_ratio / 2.0 + ascender_ratio).clamp(0.6, 1.5),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_font_request_is_not_substituted() {
        let db = Database::new();
        assert_eq!(font_search_order(&db, "Example Mono"), ["Example Mono"]);
    }

    #[test]
    fn default_metrics_place_the_baseline_inside_the_line_box() {
        let metrics = FontMetrics::default();
        assert!(metrics.baseline_ratio > metrics.ascender_ratio);
        assert!(metrics.baseline_ratio + metrics.descender_ratio < metrics.line_ratio + 0.001);
    }

    #[test]
    fn missing_explicit_font_fails_without_replacing_the_active_font() {
        let before = terminal_font();
        let error = prepare_family("Ultra Terminal Definitely Missing Mono").unwrap_err();
        assert!(error.contains("not installed"));
        assert_eq!(terminal_font(), before);
    }
}
