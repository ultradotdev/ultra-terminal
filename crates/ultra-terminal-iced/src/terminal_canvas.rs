use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};

use iced::alignment;
use iced::font::{Style, Weight};
use iced::mouse;
use iced::widget::canvas;
use iced::{Color, Font, Pixels, Point as IcedPoint, Rectangle, Renderer, Size, Theme};
use ultra_terminal_core::{
    CellSnapshot, CursorShape, HyperlinkId, PowerlineGlyph, Rect as TerminalRect, Rgb, SceneGlyph,
    SceneRun, TerminalCellPoint, TerminalInteractionSnapshot, TerminalMouseButton,
    TerminalPerformanceCounters, TerminalScene, TerminalSnapshot, TerminalTheme, UnderlineStyle,
    build_scene, powerline_shape_points,
};

use crate::font::FontMetrics;

#[cfg(test)]
use ultra_terminal_core::TerminalColor;

#[cfg(test)]
pub const STARSHIP_GLYPH_FIXTURE: &str =
    " 󰀵 keith  …/ultra-terminal  󰏗 v0.2.0  main   v1.97.1  v24.15.0  18:04 󰍛 54% \n╰─❯";
const TERMINAL_BACKGROUND_OVERDRAW: f32 = 1.0;
const POWERLINE_BRIDGE_WIDTH: f32 = 2.0;
const POWERLINE_BOTTOM_INSET: f32 = 1.0;

#[derive(Clone)]
pub struct TerminalCanvas {
    pub cache_identity: u64,
    pub snapshot: Arc<TerminalSnapshot>,
    pub interaction: TerminalInteractionSnapshot,
    pub theme: TerminalTheme,
    pub performance: Arc<TerminalPerformanceCounters>,
    pub font_size: f32,
    pub cell_width: f32,
    pub row_height: f32,
    pub focused: bool,
    pub cursor_visible: bool,
    /// Offer a blinking plain caret to the Core Animation layer
    /// (`crate::native_caret`) instead of blinking it with Metal frames.
    pub native_caret: bool,
    pub matches: Vec<(ultra_terminal_core::buffer::Cells, bool)>,
    pub selection: Option<((u16, u16), (u16, u16))>,
    pub pointer_captured: bool,
    pub application_mouse_reporting: bool,
    pub report_any_motion: bool,
    pub command_modifier: bool,
    pub font: Font,
    pub font_metrics: FontMetrics,
}

pub struct CanvasState {
    // This is only an event-delivery bridge between the press and the next
    // application layout pass. The scoped TerminalTab remains the
    // authoritative owner of pointer capture and routing.
    pressed_button: Option<TerminalMouseButton>,
    background_cache: canvas::Cache<Renderer>,
    text_cache: canvas::Cache<Renderer>,
    blink_cache: canvas::Cache<Renderer>,
    base_key: Cell<Option<TerminalVisualKey>>,
    render_state: RefCell<Option<TerminalRenderState>>,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            pressed_button: None,
            background_cache: canvas::Cache::new(),
            text_cache: canvas::Cache::new(),
            blink_cache: canvas::Cache::new(),
            base_key: Cell::new(None),
            render_state: RefCell::new(None),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TerminalVisualKey {
    cache_identity: u64,
    generation: u64,
    rows: u16,
    cols: u16,
    font_size: u32,
    cell_width: u32,
    row_height: u32,
    ascender_ratio: u32,
    descender_ratio: u32,
    baseline_ratio: u32,
    font: Font,
    theme: TerminalThemeKey,
}

#[derive(Clone)]
struct TerminalRenderState {
    generation: u64,
    visual_key: TerminalVisualKey,
    snapshot: Arc<TerminalSnapshot>,
    scene: Arc<TerminalScene>,
    interaction: TerminalInteractionSnapshot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TerminalThemeKey {
    background: Rgb,
    foreground: Rgb,
    cursor: Rgb,
    selection: Rgb,
    normal: [Rgb; 8],
    bright: [Rgb; 8],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TerminalCanvasMessage {
    Pressed {
        button: TerminalMouseButton,
        cell: TerminalCellPoint,
    },
    Released {
        button: TerminalMouseButton,
        cell: Option<TerminalCellPoint>,
    },
    Moved {
        cell: TerminalCellPoint,
        inside: bool,
    },
    Wheel {
        delta_x: f32,
        delta_y: f32,
        cell: TerminalCellPoint,
    },
    HyperlinkActivated(HyperlinkId),
}

impl canvas::Program<TerminalCanvasMessage> for TerminalCanvas {
    type State = CanvasState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<TerminalCanvasMessage>> {
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let button = terminal_mouse_button(*button)?;
                let position = cursor.position_in(bounds)?;
                let cell = self.cell_at(position);
                if button == TerminalMouseButton::Left
                    && let Some(hyperlink) = hyperlink_at(
                        &self.snapshot,
                        cell,
                        self.command_modifier,
                        self.application_mouse_reporting,
                    )
                {
                    return Some(
                        canvas::Action::publish(TerminalCanvasMessage::HyperlinkActivated(
                            hyperlink,
                        ))
                        .and_capture(),
                    );
                }
                if button != TerminalMouseButton::Left && !self.application_mouse_reporting {
                    return None;
                }
                state.pressed_button = Some(button);
                Some(
                    canvas::Action::publish(TerminalCanvasMessage::Pressed { button, cell })
                        .and_capture(),
                )
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(button)) => {
                let button = terminal_mouse_button(*button)?;
                let inside = cursor.position_in(bounds);
                let pressed_here = state.pressed_button == Some(button);
                if inside.is_none() && !self.pointer_captured && !pressed_here {
                    return None;
                }
                if pressed_here {
                    state.pressed_button = None;
                }
                let cell = inside.map(|position| self.cell_at(position)).or_else(|| {
                    cursor
                        .position()
                        .map(|position| self.clamped_cell(position, bounds))
                });
                Some(
                    canvas::Action::publish(TerminalCanvasMessage::Released { button, cell })
                        .and_capture(),
                )
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { position })
                if state.pressed_button.is_some()
                    || self.pointer_captured
                    || self.report_any_motion =>
            {
                Some(
                    canvas::Action::publish(TerminalCanvasMessage::Moved {
                        cell: self.clamped_cell(*position, bounds),
                        inside: bounds.contains(*position),
                    })
                    .and_capture(),
                )
            }
            canvas::Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let position = cursor.position_in(bounds)?;
                let (delta_x, delta_y) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (*x, *y),
                    mouse::ScrollDelta::Pixels { x, y } => {
                        (*x / self.cell_width, *y / self.row_height)
                    }
                };
                Some(
                    canvas::Action::publish(TerminalCanvasMessage::Wheel {
                        delta_x,
                        delta_y,
                        cell: self.cell_at(position),
                    })
                    .and_capture(),
                )
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let key = self.cache_key();
        let scene = self.scene(state, key);
        if state.base_key.get() != Some(key) {
            state.background_cache.clear();
            state.text_cache.clear();
            state.blink_cache.clear();
            state.base_key.set(Some(key));
        }
        let background = state
            .background_cache
            .draw(renderer, bounds.size(), |frame| {
                self.performance.record_base_geometry_build();
                frame.fill_rectangle(IcedPoint::ORIGIN, bounds.size(), rgb(self.theme.background));
                for run in &scene.runs {
                    let rect = snapped_terminal_rect(run.rect, TERMINAL_BACKGROUND_OVERDRAW);
                    frame.fill_rectangle(
                        IcedPoint::new(rect.x, rect.y),
                        Size::new(rect.width, rect.height),
                        rgb(run.background),
                    );
                }
            });

        let text = state.text_cache.draw(renderer, bounds.size(), |frame| {
            paint_scene_runs(frame, &scene, false, self, bounds.width);
        });
        let blinking_text = state.blink_cache.draw(renderer, bounds.size(), |frame| {
            paint_scene_runs(frame, &scene, true, self, bounds.width);
        });

        let mut selection = canvas::Frame::new(renderer, bounds.size());
        for ((start, end), active) in self
            .matches
            .iter()
            .copied()
            .chain(self.selection.map(|s| (s, false)))
        {
            let (start, end) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            let rows = self.snapshot.rows;
            let cols = self.snapshot.cols;
            for row in start.0..=end.0.min(rows.saturating_sub(1)) {
                let from = if row == start.0 { start.1 } else { 0 };
                let to = if row == end.0 {
                    end.1
                } else {
                    cols.saturating_sub(1)
                };
                for col in from..=to.min(cols.saturating_sub(1)) {
                    let selection_color = self
                        .snapshot
                        .cell(row, col)
                        .map(|cell| terminal_selection_color(&self.theme, cell))
                        .unwrap_or(self.theme.selection);
                    if active {
                        selection.fill_rectangle(
                            IcedPoint::new(
                                col as f32 * self.cell_width,
                                (row as f32 + 1.) * self.row_height - 2.,
                            ),
                            Size::new(self.cell_width, 2.),
                            rgb(self.theme.foreground),
                        );
                    }
                    selection.fill_rectangle(
                        IcedPoint::new(col as f32 * self.cell_width, row as f32 * self.row_height),
                        Size::new(
                            self.cell_width,
                            self.row_height - if active { 2. } else { 0. },
                        ),
                        rgb(selection_color),
                    );
                }
            }
        }

        let mut cursor_overlay = canvas::Frame::new(renderer, bounds.size());
        // The PTY cursor is the final terminal paint layer. Cell backgrounds,
        // selections, text, and Powerline geometry must never cover it.
        if self.focused {
            if let Some(scene_cursor) = &scene.cursor {
                let native = self.native_caret
                    && scene_cursor.blink
                    && crate::native_caret::is_plain(scene_cursor.shape, &scene_cursor.text)
                    && native_caret_rect(scene_cursor.shape, scene_cursor.rect, bounds)
                        .is_some_and(|rect| {
                            crate::native_caret::claim(crate::native_caret::NativeCaret {
                                rect,
                                color: rgb(scene_cursor.color),
                                blink: true,
                            })
                        });
                if !native && (!scene_cursor.blink || self.cursor_visible) {
                    let rect = cursor_paint_rect(scene_cursor.shape, scene_cursor.rect);
                    cursor_overlay.fill_rectangle(
                        IcedPoint::new(rect.x, rect.y),
                        Size::new(rect.width, rect.height),
                        rgb(scene_cursor.color),
                    );
                    if scene_cursor.shape == CursorShape::Block
                        && let Some(block) = block_rect(&scene_cursor.text, scene_cursor.rect)
                    {
                        cursor_overlay.fill_rectangle(
                            block.position(),
                            block.size(),
                            rgb(scene_cursor.text_color),
                        );
                    } else if scene_cursor.shape == CursorShape::Block
                        && !scene_cursor.text.is_empty()
                    {
                        let layout = text_row_layout(
                            scene_cursor.rect.y,
                            scene_cursor.rect.height,
                            bounds.width,
                            self.font_size,
                            self.font_metrics,
                        );
                        cursor_overlay.fill_text(canvas::Text {
                            content: scene_cursor.text.clone(),
                            position: IcedPoint::new(scene_cursor.rect.x, layout.top),
                            color: rgb(scene_cursor.text_color),
                            size: Pixels(self.font_size),
                            line_height: iced::widget::text::LineHeight::Absolute(Pixels(
                                layout.line_height,
                            )),
                            font: self.font,
                            align_x: iced::widget::text::Alignment::Left,
                            align_y: alignment::Vertical::Top,
                            shaping: iced::widget::text::Shaping::Advanced,
                            max_width: scene_cursor.rect.width + self.cell_width,
                        });
                    }
                }
            }
        }

        let mut geometry = vec![background, selection.into_geometry(), text];
        if self.cursor_visible {
            geometry.push(blinking_text);
        }
        geometry.push(cursor_overlay.into_geometry());
        geometry
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) {
            terminal_pointer_interaction(self.application_mouse_reporting)
        } else {
            mouse::Interaction::default()
        }
    }
}

fn terminal_pointer_interaction(application_mouse_reporting: bool) -> mouse::Interaction {
    if application_mouse_reporting {
        mouse::Interaction::default()
    } else {
        mouse::Interaction::Text
    }
}

fn paint_scene_runs(
    frame: &mut canvas::Frame<Renderer>,
    scene: &TerminalScene,
    blinking: bool,
    canvas: &TerminalCanvas,
    canvas_width: f32,
) {
    for (run_index, run) in scene.runs.iter().enumerate() {
        if run.blink != blinking {
            continue;
        }
        for glyph in &run.glyphs {
            if let Some(kind) = glyph.powerline {
                paint_powerline(
                    frame,
                    kind,
                    glyph.rect,
                    powerline_fill_color(glyph, run_index, &scene.runs),
                );
            } else if let Some(block) = block_rect(&glyph.text, glyph.rect) {
                frame.fill_rectangle(block.position(), block.size(), rgb(run.foreground));
            }
        }
        let text_layout = text_row_layout(
            run.rect.y,
            run.rect.height,
            canvas_width,
            canvas.font_size,
            canvas.font_metrics,
        );
        frame.with_clip(text_layout.clip, |row_frame| {
            for glyph in &run.glyphs {
                if glyph.powerline.is_some() || block_rect(&glyph.text, glyph.rect).is_some() {
                    continue;
                }
                row_frame.fill_text(canvas::Text {
                    content: glyph.text.clone(),
                    position: IcedPoint::new(glyph.rect.x, text_layout.top),
                    color: rgb(run.foreground),
                    size: Pixels(canvas.font_size),
                    line_height: iced::widget::text::LineHeight::Absolute(Pixels(
                        text_layout.line_height,
                    )),
                    font: Font {
                        weight: if run.bold {
                            Weight::Bold
                        } else {
                            canvas.font.weight
                        },
                        style: if run.italic {
                            Style::Italic
                        } else {
                            canvas.font.style
                        },
                        ..canvas.font
                    },
                    align_x: iced::widget::text::Alignment::Left,
                    align_y: alignment::Vertical::Top,
                    shaping: iced::widget::text::Shaping::Advanced,
                    max_width: glyph.rect.width + canvas.cell_width,
                });
            }
        });
        paint_underline(frame, run);
        if run.strikethrough {
            frame.fill_rectangle(
                IcedPoint::new(run.rect.x, run.rect.y + (run.rect.height * 0.55).round()),
                Size::new(run.rect.width, 1.0),
                rgb(run.foreground),
            );
        }
    }
}

fn paint_underline(frame: &mut canvas::Frame<Renderer>, run: &SceneRun) {
    let color = rgb(run.underline_color);
    let bottom = run.rect.y + run.rect.height;
    match run.underline_style {
        UnderlineStyle::None => {}
        UnderlineStyle::Single => {
            frame.fill_rectangle(
                IcedPoint::new(run.rect.x, bottom - 2.0),
                Size::new(run.rect.width, 1.0),
                color,
            );
        }
        UnderlineStyle::Double => {
            for offset in [4.0, 1.0] {
                frame.fill_rectangle(
                    IcedPoint::new(run.rect.x, bottom - offset),
                    Size::new(run.rect.width, 1.0),
                    color,
                );
            }
        }
        UnderlineStyle::Curly => {
            let points = curly_underline_points(run.rect);
            let path = canvas::Path::new(|builder| {
                if let Some(first) = points.first() {
                    builder.move_to(*first);
                    for point in points.iter().skip(1) {
                        builder.line_to(*point);
                    }
                }
            });
            frame.stroke(
                &path,
                canvas::Stroke::default().with_color(color).with_width(1.0),
            );
        }
        UnderlineStyle::Dotted => {
            let mut x = run.rect.x;
            let end = run.rect.x + run.rect.width;
            while x < end {
                frame.fill_rectangle(IcedPoint::new(x, bottom - 2.0), Size::new(1.0, 1.0), color);
                x += 3.0;
            }
        }
        UnderlineStyle::Dashed => {
            let mut x = run.rect.x;
            let end = run.rect.x + run.rect.width;
            while x < end {
                frame.fill_rectangle(
                    IcedPoint::new(x, bottom - 2.0),
                    Size::new((end - x).min(4.0), 1.0),
                    color,
                );
                x += 6.0;
            }
        }
    }
}

fn curly_underline_points(rect: TerminalRect) -> Vec<IcedPoint> {
    let end = rect.x + rect.width;
    let baseline = rect.y + rect.height - 2.5;
    let amplitude = 1.25;
    let mut points = Vec::new();
    let mut x = rect.x;
    while x <= end {
        let phase = (x - rect.x) * std::f32::consts::FRAC_PI_2;
        points.push(IcedPoint::new(x, baseline + amplitude * phase.sin()));
        x += 0.5;
    }
    if points.last().is_some_and(|point| point.x < end) {
        let phase = (end - rect.x) * std::f32::consts::FRAC_PI_2;
        points.push(IcedPoint::new(end, baseline + amplitude * phase.sin()));
    }
    points
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TextRowLayout {
    top: f32,
    line_height: f32,
    clip: Rectangle,
}

fn text_row_layout(
    row_y: f32,
    row_height: f32,
    canvas_width: f32,
    font_size: f32,
    metrics: FontMetrics,
) -> TextRowLayout {
    let baseline = row_y + font_size * metrics.baseline_ratio;
    let top = (baseline - font_size * metrics.ascender_ratio).round();
    let line_height =
        (font_size * (metrics.ascender_ratio + metrics.descender_ratio)).max(font_size);
    TextRowLayout {
        top,
        line_height,
        clip: Rectangle {
            x: 0.0,
            y: row_y,
            width: canvas_width,
            height: row_height,
        },
    }
}

impl TerminalCanvas {
    fn cache_key(&self) -> TerminalVisualKey {
        TerminalVisualKey {
            cache_identity: self.cache_identity,
            generation: self.snapshot.generation,
            rows: self.snapshot.rows,
            cols: self.snapshot.cols,
            font_size: self.font_size.to_bits(),
            cell_width: self.cell_width.to_bits(),
            row_height: self.row_height.to_bits(),
            ascender_ratio: self.font_metrics.ascender_ratio.to_bits(),
            descender_ratio: self.font_metrics.descender_ratio.to_bits(),
            baseline_ratio: self.font_metrics.baseline_ratio.to_bits(),
            font: self.font,
            theme: TerminalThemeKey {
                background: self.theme.background,
                foreground: self.theme.foreground,
                cursor: self.theme.cursor,
                selection: self.theme.selection,
                normal: self.theme.normal,
                bright: self.theme.bright,
            },
        }
    }

    fn scene(&self, state: &CanvasState, key: TerminalVisualKey) -> Arc<TerminalScene> {
        if let Some(render) = state.render_state.borrow().as_ref()
            && render.generation == self.snapshot.generation
            && render.visual_key == key
            && render.interaction == self.interaction
        {
            debug_assert!(Arc::ptr_eq(&render.snapshot, &self.snapshot));
            return Arc::clone(&render.scene);
        }
        self.performance.record_scene_build();
        let scene = Arc::new(build_scene(
            &self.snapshot,
            &self.theme,
            self.cell_width,
            self.row_height,
        ));
        *state.render_state.borrow_mut() = Some(TerminalRenderState {
            generation: self.snapshot.generation,
            visual_key: key,
            snapshot: Arc::clone(&self.snapshot),
            scene: Arc::clone(&scene),
            interaction: self.interaction,
        });
        scene
    }

    fn cell_at(&self, position: IcedPoint) -> TerminalCellPoint {
        let rows = self.snapshot.rows.max(1);
        let cols = self.snapshot.cols.max(1);
        TerminalCellPoint::new(
            ((position.y / self.row_height).floor() as u16).min(rows.saturating_sub(1)),
            ((position.x / self.cell_width).floor() as u16).min(cols.saturating_sub(1)),
        )
    }

    fn clamped_cell(&self, position: IcedPoint, bounds: Rectangle) -> TerminalCellPoint {
        self.cell_at(IcedPoint::new(
            (position.x - bounds.x).clamp(0.0, bounds.width.max(1.0) - f32::EPSILON),
            (position.y - bounds.y).clamp(0.0, bounds.height.max(1.0) - f32::EPSILON),
        ))
    }
}

fn terminal_mouse_button(button: mouse::Button) -> Option<TerminalMouseButton> {
    match button {
        mouse::Button::Left => Some(TerminalMouseButton::Left),
        mouse::Button::Middle => Some(TerminalMouseButton::Middle),
        mouse::Button::Right => Some(TerminalMouseButton::Right),
        mouse::Button::Back | mouse::Button::Forward | mouse::Button::Other(_) => None,
    }
}

fn hyperlink_at(
    snapshot: &TerminalSnapshot,
    cell: TerminalCellPoint,
    command_modifier: bool,
    application_mouse_reporting: bool,
) -> Option<HyperlinkId> {
    if !command_modifier || application_mouse_reporting {
        return None;
    }
    snapshot.cell(cell.row, cell.col)?.hyperlink
}

/// The painted caret in window coordinates, clipped to the canvas.
fn native_caret_rect(
    shape: CursorShape,
    rect: TerminalRect,
    bounds: Rectangle,
) -> Option<Rectangle> {
    let rect = cursor_paint_rect(shape, rect);
    Rectangle {
        x: bounds.x + rect.x,
        y: bounds.y + rect.y,
        width: rect.width,
        height: rect.height,
    }
    .intersection(&bounds)
}

fn cursor_paint_rect(shape: CursorShape, rect: TerminalRect) -> TerminalRect {
    match shape {
        CursorShape::Block => rect,
        CursorShape::Underline => TerminalRect {
            y: rect.y + rect.height - 2.0,
            height: 2.0,
            ..rect
        },
        CursorShape::Bar => TerminalRect { width: 2.0, ..rect },
    }
}

fn rgb(color: Rgb) -> Color {
    Color::from_rgb8(color.0, color.1, color.2)
}

const SELECTION_HUE_OPACITY: f32 = 0.55;
const MIN_SELECTION_BACKGROUND_DISTANCE: f32 = 0.08;
const MIN_SELECTED_GLYPH_CONTRAST: f32 = 4.5;

fn terminal_selection_color(theme: &TerminalTheme, cell: &CellSnapshot) -> Rgb {
    let (foreground, background) = resolved_cell_colors(theme, cell);
    let configured = mix_rgb(background, theme.selection, SELECTION_HUE_OPACITY);
    if selection_candidate_is_safe(configured, foreground, background) {
        return configured;
    }

    let mut best = configured;
    let mut best_score = selection_candidate_score(configured, foreground, background);
    let mut best_safe_amount = None;
    for fallback in [theme.contrast_light, theme.contrast_dark] {
        for amount in [0.15, 0.25, 0.35, 0.5, 0.65, 0.8, 1.0] {
            let candidate = mix_rgb(configured, fallback, amount);
            let candidate_safe = selection_candidate_is_safe(candidate, foreground, background);
            let should_replace = if candidate_safe {
                best_safe_amount.is_none_or(|best_amount| amount < best_amount)
            } else {
                best_safe_amount.is_none()
                    && selection_candidate_score(candidate, foreground, background) > best_score
            };
            if should_replace {
                best = candidate;
                best_score = selection_candidate_score(candidate, foreground, background);
                if candidate_safe {
                    best_safe_amount = Some(amount);
                }
            }
        }
    }
    best
}

fn selection_candidate_is_safe(candidate: Rgb, foreground: Rgb, background: Rgb) -> bool {
    rgb_distance(candidate, background) >= MIN_SELECTION_BACKGROUND_DISTANCE
        && contrast_ratio(candidate, foreground) >= MIN_SELECTED_GLYPH_CONTRAST
}

fn selection_candidate_score(candidate: Rgb, foreground: Rgb, background: Rgb) -> f32 {
    let background_score = rgb_distance(candidate, background) / MIN_SELECTION_BACKGROUND_DISTANCE;
    let glyph_score = contrast_ratio(candidate, foreground) / MIN_SELECTED_GLYPH_CONTRAST;
    background_score.min(glyph_score)
}

fn resolved_cell_colors(theme: &TerminalTheme, cell: &CellSnapshot) -> (Rgb, Rgb) {
    let mut foreground = theme.resolve(cell.foreground, true);
    let mut background = theme.resolve(cell.background, false);
    if cell.inverse {
        std::mem::swap(&mut foreground, &mut background);
    }
    if cell.dim {
        foreground = mix_rgb(foreground, background, 0.5);
    }
    (foreground, background)
}

fn mix_rgb(from: Rgb, toward: Rgb, amount: f32) -> Rgb {
    let amount = amount.clamp(0.0, 1.0);
    let channel = |from: u8, toward: u8| {
        (f32::from(from) + (f32::from(toward) - f32::from(from)) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgb(
        channel(from.0, toward.0),
        channel(from.1, toward.1),
        channel(from.2, toward.2),
    )
}

fn rgb_distance(left: Rgb, right: Rgb) -> f32 {
    let channel = |left: u8, right: u8| (f32::from(left) - f32::from(right)) / 255.0;
    let red = channel(left.0, right.0);
    let green = channel(left.1, right.1);
    let blue = channel(left.2, right.2);
    ((red * red + green * green + blue * blue) / 3.0).sqrt()
}

fn contrast_ratio(left: Rgb, right: Rgb) -> f32 {
    let left = relative_luminance(left);
    let right = relative_luminance(right);
    (left.max(right) + 0.05) / (left.min(right) + 0.05)
}

fn relative_luminance(color: Rgb) -> f32 {
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.0) + 0.7152 * channel(color.1) + 0.0722 * channel(color.2)
}

// A font's antialiased edges leave hairlines in adjacent QR modules. Snap
// shared boundaries, not widths, so adjoining cells meet even at fractional
// font metrics. Match whole strings so combining sequences stay with the font.
fn block_rect(text: &str, cell: TerminalRect) -> Option<Rectangle> {
    let (mut left, mut top) = (cell.x, cell.y);
    let (mut right, mut bottom) = (left + cell.width, top + cell.height);
    match text {
        "█" => {}
        "▀" => bottom = top + cell.height * 0.5,
        "▄" => top += cell.height * 0.5,
        "▌" => right = left + cell.width * 0.5,
        "▐" => left += cell.width * 0.5,
        _ => return None,
    }
    Some(Rectangle {
        x: left.round(),
        y: top.round(),
        width: right.round() - left.round(),
        height: bottom.round() - top.round(),
    })
}

fn snapped_terminal_rect(rect: TerminalRect, horizontal_overdraw: f32) -> Rectangle {
    let left = (rect.x - horizontal_overdraw).floor();
    let top = rect.y.floor();
    let right = (rect.x + rect.width + horizontal_overdraw).ceil();
    let bottom = (rect.y + rect.height).ceil();
    Rectangle {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

fn powerline_fill_color(glyph: &SceneGlyph, run_index: usize, runs: &[SceneRun]) -> Rgb {
    let Some(kind) = glyph.powerline else {
        return runs[run_index].foreground;
    };
    match kind {
        PowerlineGlyph::TriangleRight | PowerlineGlyph::RoundRight => {
            adjacent_powerline_background(glyph, run_index, runs, -1)
                .unwrap_or(runs[run_index].foreground)
        }
        PowerlineGlyph::TriangleLeft | PowerlineGlyph::RoundLeft => {
            adjacent_powerline_background(glyph, run_index, runs, 1)
                .unwrap_or(runs[run_index].foreground)
        }
    }
}

fn adjacent_powerline_background(
    glyph: &SceneGlyph,
    run_index: usize,
    runs: &[SceneRun],
    direction: i8,
) -> Option<Rgb> {
    let current = runs.get(run_index)?;
    let same_row = |run: &&SceneRun| (run.rect.y - current.rect.y).abs() <= 0.001;
    if direction < 0 {
        runs[..run_index]
            .iter()
            .rev()
            .filter(same_row)
            .find(|run| run.rect.x + run.rect.width <= glyph.rect.x + 0.001)
            .map(|run| run.background)
    } else {
        let glyph_right = glyph.rect.x + glyph.rect.width;
        runs[run_index + 1..]
            .iter()
            .filter(same_row)
            .find(|run| run.rect.x >= glyph_right - 0.001)
            .map(|run| run.background)
    }
}

fn paint_powerline(
    frame: &mut canvas::Frame,
    kind: PowerlineGlyph,
    rect: TerminalRect,
    color: Rgb,
) {
    // Keep Powerline meshes in the parent frame. Iced pastes clipped child
    // meshes before the parent's buffered rectangles, which lets the terminal
    // backgrounds cover the separators. Shared snapped bounds provide the row
    // containment without changing the paint order.
    let snapped = snapped_terminal_rect(rect, 0.0);
    let bridge_x = match kind {
        PowerlineGlyph::TriangleRight | PowerlineGlyph::RoundRight => {
            snapped.x - POWERLINE_BRIDGE_WIDTH
        }
        PowerlineGlyph::TriangleLeft | PowerlineGlyph::RoundLeft => {
            snapped.x + snapped.width - POWERLINE_BRIDGE_WIDTH
        }
    };
    frame.fill_rectangle(
        IcedPoint::new(bridge_x.floor(), snapped.y),
        Size::new(
            POWERLINE_BRIDGE_WIDTH * 2.0,
            (snapped.height - POWERLINE_BOTTOM_INSET).max(0.0),
        ),
        rgb(color),
    );
    let points = powerline_shape_points(
        kind,
        TerminalRect {
            x: snapped.x,
            y: snapped.y,
            width: snapped.width,
            // Iced's anti-aliased path fill includes the logical bottom edge.
            // Pulling the path back one logical pixel keeps its raster inside
            // the same row edge as the non-antialiased background rectangle.
            height: (snapped.height - POWERLINE_BOTTOM_INSET).max(0.0),
        },
    );
    let path = canvas::Path::new(|builder| {
        if let Some(first) = points.first() {
            builder.move_to(IcedPoint::new(first.x, first.y));
            for point in points.iter().skip(1) {
                builder.line_to(IcedPoint::new(point.x, point.y));
            }
            builder.close();
        }
    });
    frame.fill(&path, rgb(color));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ultra_terminal_core::CellSnapshot;

    const RED: Rgb = Rgb(213, 150, 167);
    const PEACH: Rgb = Rgb(226, 185, 142);

    fn run(x: f32, width: f32, background: Rgb, powerline: Option<PowerlineGlyph>) -> SceneRun {
        let rect = TerminalRect {
            x,
            y: 19.25,
            width,
            height: 15.75,
        };
        SceneRun {
            rect,
            foreground: RED,
            background,
            underline_style: UnderlineStyle::None,
            underline_color: RED,
            strikethrough: false,
            blink: false,
            hyperlink: None,
            italic: false,
            bold: false,
            glyphs: powerline
                .map(|kind| SceneGlyph {
                    rect,
                    text: "".into(),
                    powerline: Some(kind),
                })
                .into_iter()
                .collect(),
        }
    }

    fn row_bottom(rect: Rectangle) -> f32 {
        rect.y + rect.height
    }

    #[test]
    fn text_rows_are_clipped_before_the_next_terminal_row() {
        let layout = text_row_layout(18.0, 18.0, 800.0, 13.0, FontMetrics::default());
        assert_eq!(layout.clip.y, 18.0);
        assert_eq!(layout.clip.height, 18.0);
        assert_eq!(layout.clip.y + layout.clip.height, 36.0);
        assert!(layout.top >= layout.clip.y);
    }

    #[test]
    fn starship_fixture_covers_powerline_nerd_font_and_second_line_glyphs() {
        assert!(STARSHIP_GLYPH_FIXTURE.contains(''));
        assert!(STARSHIP_GLYPH_FIXTURE.contains('󰀵'));
        assert!(STARSHIP_GLYPH_FIXTURE.contains(''));
        assert!(STARSHIP_GLYPH_FIXTURE.contains('\n'));
        assert!(STARSHIP_GLYPH_FIXTURE.ends_with("╰─❯"));
    }

    fn assert_selection_is_visible(theme: &TerminalTheme, cell: CellSnapshot) {
        let (foreground, background) = resolved_cell_colors(theme, &cell);
        let selection = terminal_selection_color(theme, &cell);
        assert!(
            rgb_distance(selection, background) >= MIN_SELECTION_BACKGROUND_DISTANCE,
            "selection {selection:?} is too close to background {background:?}"
        );
        assert!(
            contrast_ratio(selection, foreground) >= MIN_SELECTED_GLYPH_CONTRAST,
            "selection {selection:?} obscures foreground {foreground:?}"
        );
    }

    #[test]
    fn terminal_selection_composites_the_terminal_theme_hue_over_the_cell() {
        let theme = TerminalTheme {
            background: Rgb(0, 0, 0),
            foreground: Rgb(255, 255, 255),
            cursor: Rgb(255, 255, 255),
            selection: Rgb(255, 0, 255),
            normal: [Rgb(0, 0, 0); 8],
            bright: [Rgb(255, 255, 255); 8],
            contrast_light: Rgb(0xff, 0xff, 0xff),
            contrast_dark: Rgb(0x00, 0x00, 0x00),
        };
        assert_eq!(
            terminal_selection_color(&theme, &CellSnapshot::default()),
            mix_rgb(theme.background, theme.selection, SELECTION_HUE_OPACITY)
        );
    }

    #[test]
    #[cfg(feature = "ultra-themes")]
    fn terminal_selection_stays_visible_across_dark_inverse_ansi_and_custom_cells() {
        // Our rule applies to our themes. Third-party themes keep to their
        // own palettes (the selection never leaves the theme's colours).
        for ultra in ultra_terminal_theme::UltraPalette::ALL {
            let theme =
                crate::palette::with_theme(ultra.theme().resolve(), crate::palette::terminal_theme);
            for cell in common_cells() {
                let (foreground, background) = resolved_cell_colors(&theme, &cell);
                let selection = terminal_selection_color(&theme, &cell);
                assert!(
                    selection_candidate_is_safe(selection, foreground, background),
                    "{}: selection {selection:?} is not visible over {cell:?}",
                    ultra.theme_name()
                );
            }
        }
    }

    #[cfg(feature = "ultra-themes")]
    fn common_cells() -> [CellSnapshot; 4] {
        [
            CellSnapshot::default(),
            CellSnapshot {
                inverse: true,
                ..CellSnapshot::default()
            },
            CellSnapshot {
                background: TerminalColor::Indexed(1),
                ..CellSnapshot::default()
            },
            CellSnapshot {
                background: TerminalColor::Rgb(Rgb(46, 52, 64)),
                foreground: TerminalColor::Rgb(Rgb(236, 239, 244)),
                ..CellSnapshot::default()
            },
        ]
    }

    #[test]
    fn terminal_selection_keeps_default_glyphs_legible_on_opposite_luminance_cells() {
        let light_theme = TerminalTheme {
            background: Rgb(0xef, 0xf1, 0xf5),
            foreground: Rgb(0x4c, 0x4f, 0x69),
            cursor: Rgb(0xdc, 0x8a, 0x78),
            selection: Rgb(0xac, 0xb0, 0xbe),
            normal: [Rgb(0x5c, 0x5f, 0x77); 8],
            bright: [Rgb(0x9c, 0xa0, 0xb0); 8],
            contrast_light: Rgb(0xef, 0xf1, 0xf5),
            contrast_dark: Rgb(0x4c, 0x4f, 0x69),
        };
        for theme in [TerminalTheme::catppuccin_frappe(), light_theme] {
            assert_selection_is_visible(
                &theme,
                CellSnapshot {
                    background: TerminalColor::Rgb(Rgb(20, 24, 35)),
                    ..CellSnapshot::default()
                },
            );
            assert_selection_is_visible(
                &theme,
                CellSnapshot {
                    background: TerminalColor::Rgb(Rgb(225, 229, 245)),
                    ..CellSnapshot::default()
                },
            );
        }
    }

    #[test]
    fn terminal_selection_uses_a_contrasting_fallback_for_light_cells() {
        let theme = TerminalTheme {
            background: Rgb(246, 247, 249),
            foreground: Rgb(25, 28, 35),
            cursor: Rgb(25, 28, 35),
            selection: Rgb(246, 247, 249),
            normal: [Rgb(80, 84, 92); 8],
            bright: [Rgb(210, 214, 222); 8],
            contrast_light: Rgb(246, 247, 249),
            contrast_dark: Rgb(25, 28, 35),
        };
        let cell = CellSnapshot::default();
        let selection = terminal_selection_color(&theme, &cell);
        assert_ne!(selection, theme.selection);
        assert_selection_is_visible(&theme, cell);
    }

    #[test]
    fn terminal_cursor_shapes_keep_their_expected_visible_geometry() {
        let cell = TerminalRect {
            x: 24.0,
            y: 36.0,
            width: 8.0,
            height: 18.0,
        };
        assert_eq!(cursor_paint_rect(CursorShape::Block, cell), cell);
        assert_eq!(
            cursor_paint_rect(CursorShape::Underline, cell),
            TerminalRect {
                y: 52.0,
                height: 2.0,
                ..cell
            }
        );
        assert_eq!(
            cursor_paint_rect(CursorShape::Bar, cell),
            TerminalRect { width: 2.0, ..cell }
        );
    }

    #[test]
    fn curly_underline_is_a_continuous_wave_inside_the_cell_row() {
        let rect = TerminalRect {
            x: 10.0,
            y: 20.0,
            width: 32.0,
            height: 18.0,
        };
        let points = curly_underline_points(rect);
        let min_y = points
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        let max_y = points
            .iter()
            .map(|point| point.y)
            .fold(f32::NEG_INFINITY, f32::max);

        assert!(points.len() > 32);
        assert!(max_y - min_y >= 2.0);
        assert!(min_y >= rect.y);
        assert!(max_y <= rect.y + rect.height);
        assert!(points.windows(2).all(|pair| pair[1].x > pair[0].x));
    }

    #[test]
    fn qr_blocks_tile_fractional_cells_without_gaps_or_overdraw() {
        let cell = |column: usize, row: usize| TerminalRect {
            x: column as f32 * 7.75,
            y: row as f32 * 16.25,
            width: 7.75,
            height: 16.25,
        };
        for i in 0..64 {
            let rect = cell(i, i);
            let full = block_rect("█", rect).unwrap();
            let upper = block_rect("▀", rect).unwrap();
            let lower = block_rect("▄", rect).unwrap();
            let left = block_rect("▌", rect).unwrap();
            let right = block_rect("▐", rect).unwrap();
            assert_eq!(upper.y, full.y);
            assert_eq!(row_bottom(upper), lower.y);
            assert_eq!(row_bottom(lower), row_bottom(full));
            assert_eq!(left.x, full.x);
            assert_eq!(left.x + left.width, right.x);
            assert_eq!(right.x + right.width, full.x + full.width);
            let next = block_rect("█", cell(i + 1, i + 1)).unwrap();
            assert_eq!(full.x + full.width, next.x);
            assert_eq!(row_bottom(full), next.y);
        }
    }

    #[test]
    fn block_geometry_leaves_text_shading_and_combined_glyphs_to_the_font() {
        let cell = run(0.0, 8.0, RED, None).rect;
        for text in ["A", " ", "░", "▓", "█\u{0301}", "██", ""] {
            assert!(block_rect(text, cell).is_none());
        }
    }

    #[test]
    fn powerline_and_background_share_the_same_snapped_row_bounds() {
        let background =
            snapped_terminal_rect(run(0.0, 52.4, RED, None).rect, TERMINAL_BACKGROUND_OVERDRAW);
        let separator = snapped_terminal_rect(
            run(52.4, 8.6, PEACH, Some(PowerlineGlyph::TriangleRight)).glyphs[0].rect,
            0.0,
        );
        assert_eq!(background.y, separator.y);
        assert_eq!(row_bottom(background), row_bottom(separator));
        assert_eq!(background.y, 19.0);
        assert_eq!(row_bottom(background), 35.0);
    }

    #[test]
    fn powerline_geometry_cannot_escape_the_snapped_row() {
        let glyph = &run(52.4, 8.6, PEACH, Some(PowerlineGlyph::TriangleRight)).glyphs[0];
        let separator = snapped_terminal_rect(glyph.rect, 0.0);
        let points = powerline_shape_points(
            glyph.powerline.unwrap(),
            TerminalRect {
                x: separator.x,
                y: separator.y,
                width: separator.width,
                height: separator.height - POWERLINE_BOTTOM_INSET,
            },
        );
        assert!(
            points
                .iter()
                .all(|point| point.y >= separator.y && point.y <= row_bottom(separator))
        );
    }

    #[test]
    fn right_facing_separator_uses_the_left_segment_background() {
        let runs = [
            run(0.0, 52.4, RED, None),
            run(52.4, 8.6, PEACH, Some(PowerlineGlyph::TriangleRight)),
        ];
        assert_eq!(powerline_fill_color(&runs[1].glyphs[0], 1, &runs), RED);
    }

    #[test]
    fn left_facing_separator_uses_the_right_segment_background() {
        let runs = [
            run(
                0.0,
                8.6,
                Rgb(51, 52, 68),
                Some(PowerlineGlyph::TriangleLeft),
            ),
            run(8.6, 52.4, PEACH, None),
        ];
        assert_eq!(powerline_fill_color(&runs[0].glyphs[0], 0, &runs), PEACH);
    }

    #[test]
    fn scene_cache_is_generation_and_visual_key_driven() {
        let performance = Arc::new(TerminalPerformanceCounters::default());
        let snapshot = Arc::new(TerminalSnapshot {
            rows: 2,
            cols: 4,
            cells: vec![CellSnapshot::default(); 8],
            cursor: (0, 0),
            cursor_shape: CursorShape::Block,
            cursor_blink: false,
            cursor_visible: true,
            application_cursor: false,
            bracketed_paste: false,
            alternate_screen: false,
            scrollback_offset: 0,
            mouse_mode: ultra_terminal_core::TerminalMouseMode::Disabled,
            mouse_encoding: ultra_terminal_core::TerminalMouseEncoding::Default,
            generation: 7,
        });
        let canvas = TerminalCanvas {
            cache_identity: 1,
            snapshot,
            interaction: TerminalInteractionSnapshot {
                generation: 7,
                cursor_blink: false,
                cursor_visible: true,
                text_blink: false,
                application_cursor: false,
                bracketed_paste: false,
                alternate_screen: false,
                scrollback_offset: 0,
                mouse_mode: ultra_terminal_core::TerminalMouseMode::Disabled,
                mouse_encoding: ultra_terminal_core::TerminalMouseEncoding::Default,
                capability: ultra_terminal_core::TerminalCapabilityState::default(),
            },
            theme: TerminalTheme::catppuccin_frappe(),
            performance: Arc::clone(&performance),
            font_size: 13.0,
            cell_width: 8.0,
            row_height: 18.0,
            focused: true,
            cursor_visible: true,
            native_caret: false,
            matches: vec![],
            selection: None,
            pointer_captured: false,
            application_mouse_reporting: false,
            report_any_motion: false,
            command_modifier: false,
            font: Font::MONOSPACE,
            font_metrics: FontMetrics::default(),
        };
        let state = CanvasState::default();
        let key = canvas.cache_key();
        let first = canvas.scene(&state, key);
        let second = canvas.scene(&state, key);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(performance.snapshot().scene_builds, 1);

        let mut changed_key = key;
        changed_key.generation = changed_key.generation.wrapping_add(1);
        let changed = canvas.scene(&state, changed_key);
        assert!(!Arc::ptr_eq(&first, &changed));
        assert_eq!(performance.snapshot().scene_builds, 2);

        let mut other_terminal = key;
        other_terminal.cache_identity = other_terminal.cache_identity.wrapping_add(1);
        let other = canvas.scene(&state, other_terminal);
        assert!(!Arc::ptr_eq(&changed, &other));
        assert_eq!(performance.snapshot().scene_builds, 3);
    }

    #[test]
    fn hyperlinks_require_command_and_local_mouse_policy() {
        let snapshot = TerminalSnapshot {
            rows: 1,
            cols: 1,
            cells: vec![CellSnapshot {
                hyperlink: Some(HyperlinkId(7)),
                ..CellSnapshot::default()
            }],
            cursor: (1, 0),
            cursor_shape: CursorShape::Block,
            cursor_blink: false,
            cursor_visible: false,
            application_cursor: false,
            bracketed_paste: false,
            alternate_screen: false,
            scrollback_offset: 0,
            mouse_mode: ultra_terminal_core::TerminalMouseMode::Disabled,
            mouse_encoding: ultra_terminal_core::TerminalMouseEncoding::Default,
            generation: 1,
        };
        let cell = TerminalCellPoint::new(0, 0);
        assert_eq!(
            hyperlink_at(&snapshot, cell, true, false),
            Some(HyperlinkId(7))
        );
        assert_eq!(hyperlink_at(&snapshot, cell, false, false), None);
        assert_eq!(hyperlink_at(&snapshot, cell, true, true), None);
    }

    #[test]
    fn pointer_stays_host_controlled_across_application_and_local_mouse_modes() {
        assert_eq!(
            terminal_pointer_interaction(true),
            mouse::Interaction::default()
        );
        assert_eq!(
            terminal_pointer_interaction(false),
            mouse::Interaction::Text
        );
    }
}
