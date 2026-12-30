use crate::{CursorShape, HyperlinkId, TerminalSnapshot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default)]
pub struct CellSnapshot {
    pub text: String,
    pub foreground: TerminalColor,
    pub background: TerminalColor,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub underline_style: UnderlineStyle,
    pub underline_color: TerminalColor,
    pub inverse: bool,
    pub blink: bool,
    pub invisible: bool,
    pub strikethrough: bool,
    pub hyperlink: Option<HyperlinkId>,
    pub wide: bool,
    pub wide_continuation: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalColor {
    #[default]
    Default,
    Indexed(u8),
    Rgb(Rgb),
}

impl CellSnapshot {
    pub(crate) fn from_cell(cell: Option<&vt100::Cell>) -> Self {
        let Some(cell) = cell else {
            return Self::default();
        };
        Self {
            text: cell.contents().to_owned(),
            foreground: map_color(cell.fgcolor()),
            background: map_color(cell.bgcolor()),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            underline_style: map_underline_style(cell.underline_style()),
            underline_color: map_color(cell.underline_color()),
            inverse: cell.inverse(),
            blink: cell.blink(),
            invisible: cell.invisible(),
            strikethrough: cell.strikethrough(),
            hyperlink: cell.hyperlink_id().map(HyperlinkId),
            wide: cell.is_wide(),
            wide_continuation: cell.is_wide_continuation(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnderlineStyle {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

fn map_underline_style(style: vt100::UnderlineStyle) -> UnderlineStyle {
    match style {
        vt100::UnderlineStyle::None => UnderlineStyle::None,
        vt100::UnderlineStyle::Single => UnderlineStyle::Single,
        vt100::UnderlineStyle::Double => UnderlineStyle::Double,
        vt100::UnderlineStyle::Curly => UnderlineStyle::Curly,
        vt100::UnderlineStyle::Dotted => UnderlineStyle::Dotted,
        vt100::UnderlineStyle::Dashed => UnderlineStyle::Dashed,
    }
}

fn map_color(color: vt100::Color) -> TerminalColor {
    match color {
        vt100::Color::Default => TerminalColor::Default,
        vt100::Color::Idx(index) => TerminalColor::Indexed(index),
        vt100::Color::Rgb(r, g, b) => TerminalColor::Rgb(Rgb(r, g, b)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalTheme {
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
    pub normal: [Rgb; 8],
    pub bright: [Rgb; 8],
    /// The theme's lightest and darkest inks. Contrast repairs (such as
    /// keeping a selection visible) move toward these, never toward colours
    /// the theme does not contain.
    pub contrast_light: Rgb,
    pub contrast_dark: Rgb,
}

impl TerminalTheme {
    /// Fixed palette for unit tests that need stable, theme-independent
    /// values. Not available to the application.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn catppuccin_frappe() -> Self {
        Self {
            background: Rgb(0x30, 0x34, 0x46),
            foreground: Rgb(0xc6, 0xd0, 0xf5),
            cursor: Rgb(0xf2, 0xd5, 0xcf),
            selection: Rgb(0x51, 0x57, 0x6d),
            normal: [
                Rgb(0x51, 0x57, 0x6d),
                Rgb(0xe7, 0x82, 0x84),
                Rgb(0xa6, 0xd1, 0x89),
                Rgb(0xe5, 0xc8, 0x90),
                Rgb(0x8c, 0xaa, 0xee),
                Rgb(0xf4, 0xb8, 0xe4),
                Rgb(0x81, 0xc8, 0xbe),
                Rgb(0xb5, 0xbf, 0xe2),
            ],
            bright: [
                Rgb(0x62, 0x68, 0x80),
                Rgb(0xe7, 0x82, 0x84),
                Rgb(0xa6, 0xd1, 0x89),
                Rgb(0xe5, 0xc8, 0x90),
                Rgb(0x8c, 0xaa, 0xee),
                Rgb(0xf4, 0xb8, 0xe4),
                Rgb(0x81, 0xc8, 0xbe),
                Rgb(0xa5, 0xad, 0xce),
            ],
            contrast_light: Rgb(0xc6, 0xd0, 0xf5),
            contrast_dark: Rgb(0x23, 0x26, 0x34),
        }
    }

    pub fn resolve(&self, color: TerminalColor, foreground: bool) -> Rgb {
        match color {
            TerminalColor::Default => {
                if foreground {
                    self.foreground
                } else {
                    self.background
                }
            }
            TerminalColor::Indexed(index @ 0..=7) => self.normal[index as usize],
            TerminalColor::Indexed(index @ 8..=15) => self.bright[index as usize - 8],
            TerminalColor::Indexed(index) => ansi_256(index),
            TerminalColor::Rgb(rgb) => rgb,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneGlyph {
    pub rect: Rect,
    pub text: String,
    pub powerline: Option<PowerlineGlyph>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneRun {
    pub rect: Rect,
    pub foreground: Rgb,
    pub background: Rgb,
    pub underline_style: UnderlineStyle,
    pub underline_color: Rgb,
    pub strikethrough: bool,
    pub blink: bool,
    pub hyperlink: Option<HyperlinkId>,
    pub italic: bool,
    pub bold: bool,
    pub glyphs: Vec<SceneGlyph>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CursorScene {
    pub rect: Rect,
    pub shape: CursorShape,
    pub color: Rgb,
    pub blink: bool,
    pub text: String,
    pub text_color: Rgb,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalScene {
    pub runs: Vec<SceneRun>,
    pub cursor: Option<CursorScene>,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerlineGlyph {
    TriangleRight,
    TriangleLeft,
    RoundRight,
    RoundLeft,
}

impl PowerlineGlyph {
    pub fn from_text(text: &str) -> Option<Self> {
        match text {
            "\u{e0b0}" => Some(Self::TriangleRight),
            "\u{e0b2}" => Some(Self::TriangleLeft),
            "\u{e0b4}" => Some(Self::RoundRight),
            "\u{e0b6}" => Some(Self::RoundLeft),
            _ => None,
        }
    }
}

pub fn build_scene(
    snapshot: &TerminalSnapshot,
    theme: &TerminalTheme,
    cell_width: f32,
    row_height: f32,
) -> TerminalScene {
    let mut scene = TerminalScene {
        width: snapshot.cols as f32 * cell_width,
        height: snapshot.rows as f32 * row_height,
        ..TerminalScene::default()
    };

    for row in 0..snapshot.rows {
        let mut active: Option<SceneRun> = None;
        for col in 0..snapshot.cols {
            let Some(cell) = snapshot.cell(row, col) else {
                continue;
            };
            if cell.wide_continuation {
                continue;
            }
            let width = cell_width * if cell.wide { 2.0 } else { 1.0 };
            let mut foreground = theme.resolve(cell.foreground, true);
            let mut background = theme.resolve(cell.background, false);
            if cell.inverse {
                std::mem::swap(&mut foreground, &mut background);
            }
            if cell.dim {
                foreground = blend(foreground, background, 0.5);
            }
            let underline_color = if cell.underline_color == TerminalColor::Default {
                foreground
            } else {
                theme.resolve(cell.underline_color, true)
            };
            let rect = Rect {
                x: col as f32 * cell_width,
                y: row as f32 * row_height,
                width,
                height: row_height,
            };
            let compatible = active.as_ref().is_some_and(|run| {
                run.foreground == foreground
                    && run.background == background
                    && run.underline_style == cell.underline_style
                    && run.underline_color == underline_color
                    && run.strikethrough == cell.strikethrough
                    && run.blink == cell.blink
                    && run.hyperlink == cell.hyperlink
                    && run.italic == cell.italic
                    && run.bold == cell.bold
                    && (run.rect.x + run.rect.width - rect.x).abs() < 0.01
            });
            if !compatible {
                if let Some(run) = active.take() {
                    scene.runs.push(run);
                }
                active = Some(SceneRun {
                    rect,
                    foreground,
                    background,
                    underline_style: cell.underline_style,
                    underline_color,
                    strikethrough: cell.strikethrough,
                    blink: cell.blink,
                    hyperlink: cell.hyperlink,
                    italic: cell.italic,
                    bold: cell.bold,
                    glyphs: Vec::new(),
                });
            } else if let Some(run) = active.as_mut() {
                run.rect.width += width;
            }
            if !cell.text.is_empty() && !cell.invisible {
                active.as_mut().unwrap().glyphs.push(SceneGlyph {
                    rect,
                    powerline: PowerlineGlyph::from_text(&cell.text),
                    text: cell.text.clone(),
                });
            }
        }
        if let Some(run) = active.take() {
            scene.runs.push(run);
        }
    }

    let (cursor_row, cursor_col) = snapshot.cursor;
    if snapshot.cursor_visible && cursor_row < snapshot.rows && cursor_col < snapshot.cols {
        let cursor_cell = snapshot.cell(cursor_row, cursor_col);
        let cursor_width = if cursor_cell.is_some_and(|cell| cell.wide) {
            cell_width * 2.0
        } else {
            cell_width
        };
        scene.cursor = Some(CursorScene {
            rect: Rect {
                x: cursor_col as f32 * cell_width,
                y: cursor_row as f32 * row_height,
                width: cursor_width,
                height: row_height,
            },
            shape: snapshot.cursor_shape,
            color: theme.cursor,
            blink: snapshot.cursor_blink,
            text: cursor_cell
                .filter(|cell| !cell.invisible)
                .map(|cell| cell.text.clone())
                .unwrap_or_default(),
            text_color: theme.background,
        });
    }
    scene
}

fn blend(foreground: Rgb, background: Rgb, amount: f32) -> Rgb {
    let channel = |foreground: u8, background: u8| {
        (f32::from(foreground) * (1.0 - amount) + f32::from(background) * amount).round() as u8
    };
    Rgb(
        channel(foreground.0, background.0),
        channel(foreground.1, background.1),
        channel(foreground.2, background.2),
    )
}

pub fn powerline_shape_points(kind: PowerlineGlyph, rect: Rect) -> Vec<Point> {
    match kind {
        PowerlineGlyph::TriangleRight => vec![
            Point {
                x: rect.x,
                y: rect.y,
            },
            Point {
                x: rect.x + rect.width,
                y: rect.y + rect.height / 2.0,
            },
            Point {
                x: rect.x,
                y: rect.y + rect.height,
            },
        ],
        PowerlineGlyph::TriangleLeft => vec![
            Point {
                x: rect.x + rect.width,
                y: rect.y,
            },
            Point {
                x: rect.x,
                y: rect.y + rect.height / 2.0,
            },
            Point {
                x: rect.x + rect.width,
                y: rect.y + rect.height,
            },
        ],
        PowerlineGlyph::RoundRight | PowerlineGlyph::RoundLeft => {
            let right = kind == PowerlineGlyph::RoundRight;
            let center_x = if right { rect.x } else { rect.x + rect.width };
            (0..=16)
                .map(|step| {
                    let theta =
                        -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * step as f32 / 16.0;
                    Point {
                        x: center_x + if right { 1.0 } else { -1.0 } * rect.width * theta.cos(),
                        y: rect.y + rect.height / 2.0 + rect.height / 2.0 * theta.sin(),
                    }
                })
                .collect()
        }
    }
}

fn ansi_256(index: u8) -> Rgb {
    if index < 16 {
        return Rgb(0, 0, 0);
    }
    if index >= 232 {
        let value = 8 + (index - 232) * 10;
        return Rgb(value, value, value);
    }
    let index = index - 16;
    let component = |value: u8| if value == 0 { 0 } else { 55 + value * 40 };
    Rgb(
        component(index / 36),
        component(index / 6 % 6),
        component(index % 6),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frappe_uses_exact_reference_base() {
        let theme = TerminalTheme::catppuccin_frappe();
        assert_eq!(theme.background, Rgb(0x30, 0x34, 0x46));
        assert_eq!(theme.foreground, Rgb(0xc6, 0xd0, 0xf5));
    }

    #[test]
    fn powerline_shapes_stay_inside_cells() {
        let rect = Rect {
            x: 10.0,
            y: 20.0,
            width: 8.0,
            height: 16.0,
        };
        for kind in [
            PowerlineGlyph::TriangleRight,
            PowerlineGlyph::TriangleLeft,
            PowerlineGlyph::RoundRight,
            PowerlineGlyph::RoundLeft,
        ] {
            assert!(powerline_shape_points(kind, rect).iter().all(|point| {
                point.x >= rect.x - 0.001
                    && point.x <= rect.x + rect.width + 0.001
                    && point.y >= rect.y - 0.001
                    && point.y <= rect.y + rect.height + 0.001
            }));
        }
    }

    #[test]
    fn detects_all_powerline_glyphs() {
        for glyph in ["\u{e0b0}", "\u{e0b2}", "\u{e0b4}", "\u{e0b6}"] {
            assert!(PowerlineGlyph::from_text(glyph).is_some());
        }
    }

    #[test]
    fn scene_applies_inverse_before_dim_and_suppresses_invisible_glyphs() {
        let snapshot = TerminalSnapshot {
            rows: 1,
            cols: 2,
            cells: vec![
                CellSnapshot {
                    text: "A".to_owned(),
                    foreground: TerminalColor::Rgb(Rgb(200, 100, 50)),
                    background: TerminalColor::Rgb(Rgb(20, 40, 60)),
                    dim: true,
                    inverse: true,
                    ..CellSnapshot::default()
                },
                CellSnapshot {
                    text: "hidden".to_owned(),
                    background: TerminalColor::Rgb(Rgb(1, 2, 3)),
                    invisible: true,
                    ..CellSnapshot::default()
                },
            ],
            cursor: (1, 0),
            cursor_shape: CursorShape::Block,
            cursor_blink: false,
            cursor_visible: false,
            application_cursor: false,
            bracketed_paste: false,
            alternate_screen: false,
            scrollback_offset: 0,
            mouse_mode: crate::TerminalMouseMode::Disabled,
            mouse_encoding: crate::TerminalMouseEncoding::Default,
            generation: 1,
        };
        let scene = build_scene(&snapshot, &TerminalTheme::catppuccin_frappe(), 8.0, 16.0);
        assert_eq!(scene.runs[0].foreground, Rgb(110, 70, 55));
        assert!(
            scene
                .runs
                .iter()
                .all(|run| run.glyphs.iter().all(|glyph| glyph.text != "hidden"))
        );
        assert_eq!(scene.runs.last().unwrap().background, Rgb(1, 2, 3));
    }

    #[test]
    fn block_cursor_spans_a_wide_cell_and_repaints_its_glyph() {
        let snapshot = TerminalSnapshot {
            rows: 1,
            cols: 2,
            cells: vec![
                CellSnapshot {
                    text: "界".to_owned(),
                    wide: true,
                    ..CellSnapshot::default()
                },
                CellSnapshot {
                    wide_continuation: true,
                    ..CellSnapshot::default()
                },
            ],
            cursor: (0, 0),
            cursor_shape: CursorShape::Block,
            cursor_blink: false,
            cursor_visible: true,
            application_cursor: false,
            bracketed_paste: false,
            alternate_screen: false,
            scrollback_offset: 0,
            mouse_mode: crate::TerminalMouseMode::Disabled,
            mouse_encoding: crate::TerminalMouseEncoding::Default,
            generation: 1,
        };
        let scene = build_scene(&snapshot, &TerminalTheme::catppuccin_frappe(), 8.0, 16.0);
        let cursor = scene.cursor.unwrap();
        assert_eq!(cursor.rect.width, 16.0);
        assert_eq!(cursor.text, "界");
    }
}
