use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::Wrapping;
use iced::widget::{column, container, rich_text, row, scrollable, space, span, text};
use iced::{Alignment, Element, Length, Padding, Task};
use iced_code_editor::{CodeEditor as VendoredEditor, CommandHistory, Message as EditorMessage};
use ultra_terminal_theme::EditorPalette;

use crate::git::{DiffHunk, DiffLine, DiffLineKind, GitDiff};
use crate::ui::controls;
use crate::ui::icons::Icon;
use crate::ui::primitives::EmbeddedActionRole;
use crate::{font, palette, syntax};

use super::metrics::{Metrics, Typography};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CodeSurfaceMode {
    #[default]
    Editable,
    ReadOnly,
    Diff,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineNumberMode {
    Hidden,
    #[default]
    Logical,
    Dual,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WrapMode {
    None,
    #[default]
    WordOrGlyph,
}

impl WrapMode {
    pub const fn from_enabled(enabled: bool) -> Self {
        if enabled {
            Self::WordOrGlyph
        } else {
            Self::None
        }
    }

    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::WordOrGlyph)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyntaxId(pub String);

impl SyntaxId {
    pub fn from_extension(extension: &str) -> Self {
        Self(if extension.is_empty() {
            "txt".to_owned()
        } else {
            extension.to_owned()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitChangeKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotationTone {
    Neutral,
    Added,
    Removed,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationBlock {
    pub title: Option<String>,
    pub body: String,
    pub tone: AnnotationTone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeAnnotation {
    GutterChange {
        line: usize,
        kind: GitChangeKind,
    },
    ConflictLine {
        line: usize,
        kind: ConflictLineKind,
    },
    InlineAfter {
        line: usize,
        text: String,
        tone: AnnotationTone,
    },
    BlockBefore {
        line: usize,
        content: AnnotationBlock,
    },
    BlockAfter {
        line: usize,
        content: AnnotationBlock,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictLineKind {
    Marker,
    Target,
    Incoming,
    Base,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSurfaceConfig {
    pub mode: CodeSurfaceMode,
    pub wrap_mode: WrapMode,
    pub line_numbers: LineNumberMode,
    pub syntax: SyntaxId,
    pub annotations: Vec<CodeAnnotation>,
}

impl Default for CodeSurfaceConfig {
    fn default() -> Self {
        Self {
            mode: CodeSurfaceMode::Editable,
            wrap_mode: WrapMode::WordOrGlyph,
            line_numbers: LineNumberMode::Logical,
            syntax: SyntaxId::default(),
            annotations: Vec::new(),
        }
    }
}

pub struct CodeSurface {
    editor: VendoredEditor,
    config: CodeSurfaceConfig,
    focused: bool,
}

impl CodeSurface {
    pub fn new(content: &str, config: CodeSurfaceConfig) -> Self {
        Self::new_with_history(content, config, CommandHistory::new(100))
    }

    pub fn new_with_history(
        content: &str,
        config: CodeSurfaceConfig,
        history: CommandHistory,
    ) -> Self {
        let mut editor = VendoredEditor::new(content, &config.syntax.0);
        editor.set_shared_history(history);
        editor.set_wrap_enabled(config.wrap_mode.is_enabled());
        editor.set_line_numbers_enabled(config.line_numbers != LineNumberMode::Hidden);
        editor.set_folding_enabled(false);
        editor.set_font(crate::font::terminal_font());
        editor.set_font_size(crate::ui::metrics::Typography::PRIMARY, true);
        editor.set_theme(editor_style(palette::editor(), false));
        editor.set_gutter_annotations(gutter_annotations(&config.annotations));
        editor.set_line_annotations(line_annotations(&config.annotations));
        editor.mark_saved();
        Self {
            editor,
            config,
            focused: false,
        }
    }

    pub fn sync_document_content(&mut self, content: &str) {
        self.editor.sync_document_content(content);
    }

    pub fn content(&self) -> String {
        self.editor.content()
    }

    pub fn mode(&self) -> CodeSurfaceMode {
        self.config.mode
    }

    pub fn wrap_enabled(&self) -> bool {
        self.editor.wrap_enabled()
    }

    pub fn set_wrap_enabled(&mut self, enabled: bool) {
        self.config.wrap_mode = WrapMode::from_enabled(enabled);
        self.editor.set_wrap_enabled(enabled);
    }

    pub fn set_syntax(&mut self, syntax: SyntaxId) {
        if self.config.syntax == syntax {
            return;
        }
        self.editor.set_syntax(syntax.0.clone());
        self.config.syntax = syntax;
    }

    pub fn annotations(&self) -> &[CodeAnnotation] {
        &self.config.annotations
    }

    pub fn set_annotations(&mut self, annotations: Vec<CodeAnnotation>) {
        self.editor
            .set_gutter_annotations(gutter_annotations(&annotations));
        self.editor
            .set_line_annotations(line_annotations(&annotations));
        self.config.annotations = annotations;
    }

    pub fn is_modified(&self) -> bool {
        self.editor.is_modified()
    }

    pub fn can_undo(&self) -> bool {
        self.editor.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.editor.can_redo()
    }

    pub fn has_selection(&self) -> bool {
        self.editor.has_selection()
    }

    pub fn mark_saved(&mut self) {
        self.editor.mark_saved();
    }

    pub fn refresh_theme(&mut self) {
        self.editor
            .set_theme(editor_style(palette::editor(), self.focused));
        self.editor
            .set_gutter_annotations(gutter_annotations(&self.config.annotations));
        self.editor
            .set_line_annotations(line_annotations(&self.config.annotations));
    }

    pub fn refresh_font(&mut self) {
        self.editor.set_font(crate::font::terminal_font());
        self.editor
            .set_font_size(crate::ui::metrics::Typography::PRIMARY, true);
    }

    pub fn cursor_position(&self) -> (usize, usize) {
        self.editor.cursor_position()
    }

    pub fn viewport_scroll(&self) -> f32 {
        self.editor.viewport_scroll()
    }

    pub fn restore_view_state(
        &mut self,
        cursor_line: usize,
        cursor_column: usize,
        viewport_scroll: f32,
    ) {
        let _ = self.editor.set_cursor(cursor_line, cursor_column);
        self.editor.set_viewport_scroll(viewport_scroll);
        self.lose_focus();
    }

    pub fn lose_focus(&mut self) {
        self.focused = false;
        self.editor
            .set_theme(editor_style(palette::editor(), false));
        self.editor.lose_focus();
        self.editor.reset_focus_lock();
    }

    pub fn gain_focus(&mut self) {
        self.focused = true;
        self.editor.set_theme(editor_style(palette::editor(), true));
        self.editor.request_focus();
        let _ = self.editor.update(&EditorMessage::CanvasFocusGained);
    }

    /// Advances the caret blink. Driven by the app's blink tick, which
    /// rests (stops) when idle so no frames are rendered.
    pub fn blink_caret(&mut self) {
        let _ = self.editor.update(&EditorMessage::Tick);
    }

    /// Leaves the caret steadily visible, for when blinking rests.
    pub fn rest_caret(&mut self) {
        self.editor.reset_cursor_blink();
    }

    pub fn update(&mut self, message: &EditorMessage) -> Task<EditorMessage> {
        if self.config.mode != CodeSurfaceMode::Editable && mutates_document(message) {
            return Task::none();
        }
        self.editor.update(message)
    }

    pub fn view(&self) -> Element<'_, EditorMessage> {
        self.editor.view()
    }
}

pub struct DiffViewer {
    config: CodeSurfaceConfig,
}

const DIFF_WINDOW_THRESHOLD: usize = 240;
const DIFF_WINDOW_HEIGHT: f32 = 480.0;

enum DiffDocumentRow<'a> {
    Header(usize, &'a DiffHunk),
    Unified(&'a DiffLine),
    SideBySide {
        left: Option<&'a DiffLine>,
        right: Option<&'a DiffLine>,
    },
}

#[derive(Clone)]
pub struct DiffHunkActions<Message> {
    pub stage: Option<Message>,
    pub unstage: Option<Message>,
    pub revert: Option<Message>,
    pub enabled: bool,
}

impl DiffViewer {
    pub fn new(diff: &GitDiff, wrap: bool) -> Self {
        let extension = diff
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        Self {
            config: CodeSurfaceConfig {
                mode: CodeSurfaceMode::Diff,
                wrap_mode: WrapMode::from_enabled(wrap),
                line_numbers: LineNumberMode::Dual,
                syntax: SyntaxId::from_extension(extension),
                annotations: Vec::new(),
            },
        }
    }

    pub fn view<'a, Message: Clone + 'a>(
        &self,
        diff: &'a GitDiff,
        side_by_side: bool,
    ) -> Element<'a, Message> {
        let content = self.diff_document(diff, side_by_side);
        let gutter_width = diff_gutter_width(diff);
        let content_width = if self.config.wrap_mode.is_enabled() {
            Length::Fill
        } else {
            let longest = diff
                .hunks
                .iter()
                .flat_map(|hunk| &hunk.lines)
                .map(|line| line.text.chars().count())
                .max()
                .unwrap_or_default() as f32;
            Length::Fixed(
                longest * Metrics::CODE_CHARACTER_ESTIMATE
                    + if side_by_side {
                        gutter_width * 2.0
                    } else {
                        gutter_width * 2.0 + Metrics::SPACE_4
                    },
            )
        };
        let content = container(content)
            .width(content_width)
            .height(Length::Shrink)
            .clip(true);
        let scrollbar = Scrollbar::new()
            .width(Metrics::DIFF_SCROLLBAR)
            .scroller_width(Metrics::DIFF_SCROLLBAR)
            .spacing(0);
        let direction = if self.config.wrap_mode.is_enabled() {
            Direction::Vertical(scrollbar)
        } else {
            Direction::Both {
                vertical: scrollbar,
                horizontal: scrollbar,
            }
        };
        scrollable(content)
            .style(palette::scrollable)
            .id(iced::widget::Id::from(format!(
                "git-diff-{}-{:?}",
                diff.path.display(),
                diff.source
            )))
            .direction(direction)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    pub fn view_embedded<'a, Message: Clone + 'a>(
        &self,
        diff: &'a GitDiff,
        side_by_side: bool,
    ) -> Element<'a, Message> {
        container(self.diff_document(diff, side_by_side))
            .width(Length::Fill)
            .height(Length::Shrink)
            .clip(true)
            .into()
    }

    pub fn embedded_estimated_height(diff: &GitDiff) -> f32 {
        let hunk_count = diff.hunks.len();
        let line_count = diff
            .hunks
            .iter()
            .map(|hunk| hunk.lines.len())
            .sum::<usize>();
        if hunk_count.saturating_add(line_count) > DIFF_WINDOW_THRESHOLD {
            DIFF_WINDOW_HEIGHT
        } else {
            hunk_count as f32 * Metrics::DIFF_HUNK_HEADER + line_count as f32 * 24.0
        }
    }

    pub fn view_embedded_windowed<'a, Message: Clone + 'a>(
        &self,
        diff: &'a GitDiff,
        side_by_side: bool,
        scroll_offset: f32,
        viewport_height: f32,
        on_scroll: impl Fn(f32, f32) -> Message + 'a,
    ) -> Element<'a, Message> {
        let rows = diff_document_rows(diff, side_by_side);
        if rows.len() <= DIFF_WINDOW_THRESHOLD {
            return self.view_embedded(diff, side_by_side);
        }
        self.windowed_document(
            diff,
            side_by_side,
            scroll_offset,
            viewport_height,
            &[],
            on_scroll,
        )
    }

    pub fn view_embedded_windowed_with_actions<'a, Message: Clone + 'a>(
        &self,
        diff: &'a GitDiff,
        side_by_side: bool,
        scroll_offset: f32,
        viewport_height: f32,
        actions: &[DiffHunkActions<Message>],
        on_scroll: impl Fn(f32, f32) -> Message + 'a,
    ) -> Element<'a, Message> {
        let rows = diff_document_rows(diff, side_by_side);
        if rows.len() <= DIFF_WINDOW_THRESHOLD {
            return container(self.diff_document_with_actions(diff, side_by_side, actions))
                .width(Length::Fill)
                .height(Length::Shrink)
                .clip(true)
                .into();
        }
        self.windowed_document(
            diff,
            side_by_side,
            scroll_offset,
            viewport_height,
            actions,
            on_scroll,
        )
    }

    fn windowed_document<'a, Message: Clone + 'a>(
        &self,
        diff: &'a GitDiff,
        side_by_side: bool,
        scroll_offset: f32,
        viewport_height: f32,
        actions: &[DiffHunkActions<Message>],
        on_scroll: impl Fn(f32, f32) -> Message + 'a,
    ) -> Element<'a, Message> {
        let rows = diff_document_rows(diff, side_by_side);
        let gutter_width = diff_gutter_width(diff);
        let items = rows
            .iter()
            .map(|row| crate::ui::virtual_list::VirtualListItem {
                height: match row {
                    DiffDocumentRow::Header(_, _) => Metrics::DIFF_HUNK_HEADER,
                    DiffDocumentRow::Unified(_) | DiffDocumentRow::SideBySide { .. } => 24.0,
                },
            })
            .collect::<Vec<_>>();
        let plan = crate::ui::virtual_list::VirtualListPlan::resolve(
            &items,
            0.0,
            scroll_offset,
            viewport_height.max(DIFF_WINDOW_HEIGHT),
        );
        let mut document = column![].spacing(0);
        if plan.leading_space > 0.0 {
            document = document.push(space().height(plan.leading_space));
        }
        for row in &rows[plan.range] {
            document = document.push(match row {
                DiffDocumentRow::Header(index, hunk) => self.hunk_header(hunk, actions.get(*index)),
                DiffDocumentRow::Unified(line) => self.unified_line(line, gutter_width),
                DiffDocumentRow::SideBySide { left, right } => {
                    self.side_by_side_line(*left, *right, gutter_width)
                }
            });
        }
        if plan.trailing_space > 0.0 {
            document = document.push(space().height(plan.trailing_space));
        }
        let scrollbar = Scrollbar::new()
            .width(Metrics::DIFF_SCROLLBAR)
            .scroller_width(Metrics::DIFF_SCROLLBAR)
            .spacing(0);
        scrollable(container(document).width(Length::Fill).clip(true))
            .style(palette::scrollable)
            .id(iced::widget::Id::from(format!(
                "git-diff-window-{}-{:?}",
                diff.path.display(),
                diff.source
            )))
            .on_scroll(move |viewport| {
                on_scroll(viewport.absolute_offset().y, viewport.bounds().height)
            })
            .direction(Direction::Vertical(scrollbar))
            .width(Length::Fill)
            .height(Length::Fixed(DIFF_WINDOW_HEIGHT))
            .into()
    }

    fn diff_document<'a, Message: Clone + 'a>(
        &self,
        diff: &'a GitDiff,
        side_by_side: bool,
    ) -> Element<'a, Message> {
        debug_assert_eq!(self.config.mode, CodeSurfaceMode::Diff);
        debug_assert_eq!(self.config.line_numbers, LineNumberMode::Dual);
        let gutter_width = diff_gutter_width(diff);
        let mut document = column![].spacing(0);
        for row in diff_document_rows(diff, side_by_side) {
            document = document.push(match row {
                DiffDocumentRow::Header(_, hunk) => self.hunk_header::<Message>(hunk, None),
                DiffDocumentRow::Unified(line) => self.unified_line(line, gutter_width),
                DiffDocumentRow::SideBySide { left, right } => {
                    self.side_by_side_line(left, right, gutter_width)
                }
            });
        }
        document.into()
    }

    fn diff_document_with_actions<'a, Message: Clone + 'a>(
        &self,
        diff: &'a GitDiff,
        side_by_side: bool,
        actions: &[DiffHunkActions<Message>],
    ) -> Element<'a, Message> {
        let gutter_width = diff_gutter_width(diff);
        let mut document = column![].spacing(0);
        for row in diff_document_rows(diff, side_by_side) {
            document = document.push(match row {
                DiffDocumentRow::Header(index, hunk) => self.hunk_header(hunk, actions.get(index)),
                DiffDocumentRow::Unified(line) => self.unified_line(line, gutter_width),
                DiffDocumentRow::SideBySide { left, right } => {
                    self.side_by_side_line(left, right, gutter_width)
                }
            });
        }
        document.into()
    }

    fn hunk_header<'a, Message: Clone + 'a>(
        &self,
        hunk: &DiffHunk,
        actions: Option<&DiffHunkActions<Message>>,
    ) -> Element<'a, Message> {
        let header = format!(
            "@@ -{},{} +{},{} @@",
            hunk.old_range.start, hunk.old_range.count, hunk.new_range.start, hunk.new_range.count
        );
        let mut content = row![
            text(header)
                .font(font::terminal_font())
                .size(Typography::CODE)
                .color(palette::git_hunk_text()),
            space().width(Length::Fill),
        ]
        .spacing(Metrics::CONTROL_INLINE_GAP)
        .align_y(Alignment::Center);
        if let Some(actions) = actions {
            if let Some(message) = actions.stage.clone() {
                content = content.push(controls::embedded_icon_button_guarded(
                    EmbeddedActionRole::ItemTrailing,
                    Icon::Stage,
                    "Stage hunk",
                    false,
                    actions.enabled,
                    message,
                ));
            }
            if let Some(message) = actions.unstage.clone() {
                content = content.push(controls::embedded_icon_button_guarded(
                    EmbeddedActionRole::ItemTrailing,
                    Icon::Unstage,
                    "Unstage hunk",
                    false,
                    actions.enabled,
                    message,
                ));
            }
            if let Some(message) = actions.revert.clone() {
                content = content.push(controls::embedded_icon_button_guarded(
                    EmbeddedActionRole::ItemDestructive,
                    Icon::Discard,
                    "Revert hunk",
                    false,
                    actions.enabled,
                    message,
                ));
            }
        }
        container(content)
            .width(Length::Fill)
            .height(Metrics::DIFF_HUNK_HEADER)
            .padding(Padding::from([0.0, Metrics::SPACE_2]))
            .style(palette::diff_hunk)
            .into()
    }

    fn unified_line<'a, Message: 'a>(
        &self,
        line: &'a DiffLine,
        gutter_width: f32,
    ) -> Element<'a, Message> {
        container(
            row![
                line_number(line.old_line, gutter_width),
                line_number(line.new_line, gutter_width),
                code_cell(&self.config.syntax.0, &line.text, self.config.wrap_mode,),
            ]
            .spacing(0)
            .align_y(DIFF_ROW_ALIGNMENT),
        )
        .width(Length::Fill)
        .style(diff_style(line.kind))
        .into()
    }

    fn side_by_side_line<'a, Message: 'a>(
        &self,
        left: Option<&'a DiffLine>,
        right: Option<&'a DiffLine>,
        gutter_width: f32,
    ) -> Element<'a, Message> {
        let left_content = diff_side_or_empty(
            left,
            &self.config.syntax.0,
            self.config.wrap_mode,
            true,
            gutter_width,
        );
        let right_content = diff_side_or_empty(
            right,
            &self.config.syntax.0,
            self.config.wrap_mode,
            false,
            gutter_width,
        );
        container(
            row![
                container(left_content)
                    .width(Length::FillPortion(1))
                    .style(diff_style(
                        left.map_or(DiffLineKind::Context, |line| line.kind)
                    )),
                container("")
                    .width(Metrics::HAIRLINE)
                    .height(Length::Fill)
                    .style(palette::separator),
                container(right_content)
                    .width(Length::FillPortion(1))
                    .style(diff_style(
                        right.map_or(DiffLineKind::Context, |line| line.kind)
                    )),
            ]
            .spacing(0)
            .align_y(DIFF_ROW_ALIGNMENT),
        )
        .width(Length::Fill)
        .style(palette::transparent)
        .into()
    }
}

fn diff_document_rows(diff: &GitDiff, side_by_side: bool) -> Vec<DiffDocumentRow<'_>> {
    let mut rows = Vec::with_capacity(
        diff.hunks.len()
            + diff
                .hunks
                .iter()
                .map(|hunk| hunk.lines.len())
                .sum::<usize>(),
    );
    for (index, hunk) in diff.hunks.iter().enumerate() {
        rows.push(DiffDocumentRow::Header(index, hunk));
        if side_by_side {
            rows.extend(
                side_by_side_rows(&hunk.lines)
                    .into_iter()
                    .map(|(left, right)| DiffDocumentRow::SideBySide { left, right }),
            );
        } else {
            rows.extend(hunk.lines.iter().map(DiffDocumentRow::Unified));
        }
    }
    rows
}

fn side_by_side_rows(lines: &[DiffLine]) -> Vec<(Option<&DiffLine>, Option<&DiffLine>)> {
    let mut rows = Vec::with_capacity(lines.len());
    let mut index = 0;
    while index < lines.len() {
        match lines[index].kind {
            DiffLineKind::Context => {
                rows.push((Some(&lines[index]), Some(&lines[index])));
                index += 1;
            }
            DiffLineKind::Added => {
                rows.push((None, Some(&lines[index])));
                index += 1;
            }
            DiffLineKind::Removed => {
                let removed_start = index;
                while index < lines.len() && lines[index].kind == DiffLineKind::Removed {
                    index += 1;
                }
                let removed_end = index;
                let added_start = index;
                while index < lines.len() && lines[index].kind == DiffLineKind::Added {
                    index += 1;
                }
                let added_end = index;
                let pair_count = (removed_end - removed_start).max(added_end - added_start);
                for offset in 0..pair_count {
                    rows.push((
                        lines
                            .get(removed_start + offset)
                            .filter(|_| removed_start + offset < removed_end),
                        lines
                            .get(added_start + offset)
                            .filter(|_| added_start + offset < added_end),
                    ));
                }
            }
        }
    }
    rows
}

fn diff_side<'a, Message: 'a>(
    number: Option<u32>,
    extension: &str,
    content: &'a str,
    wrap_mode: WrapMode,
    gutter_width: f32,
) -> Element<'a, Message> {
    row![
        line_number(number, gutter_width),
        code_cell(extension, content, wrap_mode),
    ]
    .spacing(0)
    .align_y(DIFF_ROW_ALIGNMENT)
    .into()
}

fn diff_side_or_empty<'a, Message: 'a>(
    line: Option<&'a DiffLine>,
    extension: &str,
    wrap_mode: WrapMode,
    old_side: bool,
    gutter_width: f32,
) -> Element<'a, Message> {
    let number = line.and_then(|line| {
        if old_side {
            line.old_line
        } else {
            line.new_line
        }
    });
    diff_side(
        number,
        extension,
        line.map_or("", |line| line.text.as_str()),
        wrap_mode,
        gutter_width,
    )
}

const DIFF_ROW_ALIGNMENT: Alignment = Alignment::Start;

fn diff_gutter_width(diff: &GitDiff) -> f32 {
    let max_line = diff
        .hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .flat_map(|line| [line.old_line, line.new_line])
        .flatten()
        .max()
        .unwrap_or(1);
    let digits = max_line.ilog10() + 1;
    (digits as f32 * Metrics::CODE_CHARACTER_ESTIMATE + Metrics::DIFF_GUTTER_TRAILING_GAP).ceil()
}

fn line_number<'a, Message: 'a>(number: Option<u32>, gutter_width: f32) -> Element<'a, Message> {
    container(
        text(number.map(|number| number.to_string()).unwrap_or_default())
            .font(font::terminal_font())
            .size(Typography::METADATA)
            .color(palette::color(palette::editor().gutter_foreground)),
    )
    .width(gutter_width)
    .padding(Padding {
        top: Metrics::SPACE_1,
        right: 0.0,
        bottom: Metrics::SPACE_1,
        left: 0.0,
    })
    .align_right(gutter_width)
    .into()
}

fn highlighted_code<'a, Message: 'a>(
    extension: &str,
    content: &'a str,
    wrap_mode: WrapMode,
) -> Element<'a, Message> {
    let spans: Vec<iced::advanced::text::Span<'a, (), iced::Font>> =
        syntax::highlighted_line(extension, content)
            .into_iter()
            .map(|(segment, highlight)| {
                let format = syntax::format(&highlight);
                span(segment)
                    .color_maybe(format.color)
                    .font_maybe(format.font)
                    .underline(highlight.font_style.underline)
                    .strikethrough(highlight.font_style.strikethrough)
            })
            .collect::<Vec<_>>();
    rich_text(spans)
        .font(font::terminal_font())
        .size(Typography::CODE)
        .width(Length::Fill)
        .wrapping(if wrap_mode.is_enabled() {
            Wrapping::WordOrGlyph
        } else {
            Wrapping::None
        })
        .into()
}

fn code_cell<'a, Message: 'a>(
    extension: &str,
    content: &'a str,
    wrap_mode: WrapMode,
) -> Element<'a, Message> {
    container(highlighted_code(extension, content, wrap_mode))
        .width(Length::Fill)
        .padding(Padding::from([
            Metrics::SPACE_1 as u16,
            Metrics::SPACE_1 as u16,
        ]))
        .center_y(Length::Shrink)
        .into()
}

fn diff_style(kind: DiffLineKind) -> fn(&iced::Theme) -> iced::widget::container::Style {
    match kind {
        DiffLineKind::Added => palette::diff_added,
        DiffLineKind::Removed => palette::diff_removed,
        DiffLineKind::Context => palette::transparent,
    }
}

fn gutter_annotations(annotations: &[CodeAnnotation]) -> Vec<iced_code_editor::GutterAnnotation> {
    let vcs = palette::vcs();
    annotations
        .iter()
        .filter_map(|annotation| {
            let CodeAnnotation::GutterChange { line, kind } = annotation else {
                return None;
            };
            let role = match kind {
                GitChangeKind::Added => vcs.added_gutter,
                GitChangeKind::Modified => vcs.modified_gutter,
                GitChangeKind::Deleted => vcs.removed_gutter,
            };
            Some(iced_code_editor::GutterAnnotation {
                line: *line,
                color: palette::color(role),
            })
        })
        .collect()
}

fn line_annotations(annotations: &[CodeAnnotation]) -> Vec<iced_code_editor::LineAnnotation> {
    let vcs = palette::vcs();
    annotations
        .iter()
        .filter_map(|annotation| {
            let CodeAnnotation::ConflictLine { line, kind } = annotation else {
                return None;
            };
            let role = match kind {
                ConflictLineKind::Marker => vcs.conflict_background,
                ConflictLineKind::Target => vcs.removed_background,
                ConflictLineKind::Incoming => vcs.added_background,
                ConflictLineKind::Base => vcs.modified_background,
            };
            Some(iced_code_editor::LineAnnotation {
                line: *line,
                color: palette::color(role),
            })
        })
        .collect()
}

fn mutates_document(message: &EditorMessage) -> bool {
    matches!(
        message,
        EditorMessage::CharacterInput(_)
            | EditorMessage::Backspace
            | EditorMessage::Delete
            | EditorMessage::Enter
            | EditorMessage::Tab
            | EditorMessage::Paste(_)
            | EditorMessage::DeleteSelection
            | EditorMessage::Undo
            | EditorMessage::Redo
            | EditorMessage::ReplaceNext
            | EditorMessage::ReplaceAll
            | EditorMessage::ImeCommit(_)
            | EditorMessage::MoveLineUp
            | EditorMessage::MoveLineDown
            | EditorMessage::DuplicateLineUp
            | EditorMessage::DuplicateLineDown
    )
}

fn editor_style(editor: EditorPalette, focused: bool) -> iced_code_editor::Style {
    iced_code_editor::Style {
        background: palette::color(if focused {
            editor.background_focused
        } else {
            editor.background
        }),
        text_color: palette::color(editor.foreground),
        gutter_background: palette::color(if focused {
            editor.gutter_background_focused
        } else {
            editor.gutter_background
        }),
        gutter_border: palette::color(editor.gutter_separator),
        line_number_color: palette::color(editor.gutter_foreground),
        scrollbar_background: palette::color(editor.scrollbar_track),
        scroller_color: palette::color(editor.scrollbar_thumb),
        current_line_highlight: palette::color(editor.current_line),
        caret_color: palette::color(editor.caret),
        selection_color: palette::color(editor.selection),
        search_match_color: palette::color(editor.search_match),
        current_search_match_color: palette::color(editor.current_search_match),
        ime_preedit_color: palette::color(editor.ime_preedit),
        syntax: syntax::syntax_palette(&editor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The code editor paints only the active theme's colours, focused or
    /// not, in each Ultra theme.
    #[test]
    fn editor_style_paints_only_theme_colors() {
        for ultra in ultra_terminal_theme::builtin_themes() {
            let resolved = ultra.resolve();
            let allowed: Vec<iced::Color> = resolved
                .color_set()
                .into_iter()
                .map(palette::color)
                .collect();
            for focused in [false, true] {
                let style =
                    palette::with_theme(resolved, || editor_style(palette::editor(), focused));
                let s = style.syntax;
                for (label, value) in [
                    ("background", style.background),
                    ("text", style.text_color),
                    ("gutter", style.gutter_background),
                    ("gutter border", style.gutter_border),
                    ("line number", style.line_number_color),
                    ("scrollbar", style.scrollbar_background),
                    ("scroller", style.scroller_color),
                    ("current line", style.current_line_highlight),
                    ("caret", style.caret_color),
                    ("selection", style.selection_color),
                    ("search match", style.search_match_color),
                    ("current match", style.current_search_match_color),
                    ("ime preedit", style.ime_preedit_color),
                    ("plain", s.plain),
                    ("keyword", s.keyword),
                    ("string", s.string),
                    ("comment", s.comment),
                    ("function", s.function),
                    ("type", s.r#type),
                    ("number", s.number),
                    ("punctuation", s.punctuation),
                    ("heading", s.markup_heading),
                    ("bold", s.markup_bold),
                    ("italic", s.markup_italic),
                    ("code", s.markup_code),
                    ("list", s.markup_list),
                    ("quote", s.markup_quote),
                ] {
                    assert!(
                        allowed.contains(&value),
                        "{} focused={focused}: editor {label} {value:?} is not a theme colour",
                        ultra.name
                    );
                }
                let annotations = palette::with_theme(resolved, || {
                    line_annotations(&[
                        CodeAnnotation::ConflictLine {
                            line: 0,
                            kind: ConflictLineKind::Marker,
                        },
                        CodeAnnotation::ConflictLine {
                            line: 1,
                            kind: ConflictLineKind::Incoming,
                        },
                    ])
                });
                for annotation in annotations {
                    assert!(allowed.contains(&annotation.color));
                }
            }
        }
    }

    #[test]
    fn caret_blinks_on_ticks_and_rests_visible() {
        let mut surface = CodeSurface::new("hello", CodeSurfaceConfig::default());
        surface.gain_focus();
        assert!(surface.editor.caret_visible());
        // The editor flips at most once per 530 ms blink interval.
        std::thread::sleep(std::time::Duration::from_millis(560));
        surface.blink_caret();
        assert!(!surface.editor.caret_visible());
        surface.rest_caret();
        assert!(surface.editor.caret_visible());
    }

    #[test]
    fn defaults_enable_wrapping_and_logical_line_numbers() {
        let config = CodeSurfaceConfig::default();
        assert_eq!(config.wrap_mode, WrapMode::WordOrGlyph);
        assert_eq!(config.line_numbers, LineNumberMode::Logical);
        assert_eq!(config.mode, CodeSurfaceMode::Editable);
    }

    #[test]
    fn wrapped_diff_rows_anchor_gutters_to_the_first_visual_line() {
        assert_eq!(DIFF_ROW_ALIGNMENT, Alignment::Start);
    }

    #[test]
    fn side_by_side_rows_pair_replacements_in_one_shared_visual_row() {
        let lines = vec![
            DiffLine {
                old_line: Some(1),
                new_line: None,
                kind: DiffLineKind::Removed,
                text: "before".to_owned(),
            },
            DiffLine {
                old_line: None,
                new_line: Some(1),
                kind: DiffLineKind::Added,
                text: "after".to_owned(),
            },
            DiffLine {
                old_line: Some(2),
                new_line: Some(2),
                kind: DiffLineKind::Context,
                text: "context".to_owned(),
            },
        ];

        let rows = side_by_side_rows(&lines);

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0.map(|line| line.text.as_str()), Some("before"));
        assert_eq!(rows[0].1.map(|line| line.text.as_str()), Some("after"));
        assert_eq!(rows[1].0.map(|line| line.text.as_str()), Some("context"));
        assert_eq!(rows[1].1.map(|line| line.text.as_str()), Some("context"));
    }

    #[test]
    fn diff_gutters_are_compact_and_expand_only_for_line_number_digits() {
        let diff_with_line = |line| GitDiff {
            path: "gutter.rs".into(),
            source: crate::git::DiffSource::Unstaged,
            file_header: Vec::new(),
            hunks: vec![DiffHunk {
                old_range: crate::git::LineRange {
                    start: line,
                    count: 1,
                },
                new_range: crate::git::LineRange {
                    start: line,
                    count: 1,
                },
                lines: vec![DiffLine {
                    old_line: Some(line),
                    new_line: Some(line),
                    kind: DiffLineKind::Context,
                    text: "line".to_owned(),
                }],
                raw: Vec::new(),
                fingerprint: crate::git::GitHunkFingerprint([0; 32]),
            }],
        };

        assert_eq!(diff_gutter_width(&diff_with_line(12)), 19.0);
        assert_eq!(diff_gutter_width(&diff_with_line(12_345)), 40.0);
    }

    #[test]
    fn read_only_surfaces_reject_document_mutations() {
        let mut surface = CodeSurface::new(
            "before",
            CodeSurfaceConfig {
                mode: CodeSurfaceMode::ReadOnly,
                ..CodeSurfaceConfig::default()
            },
        );
        let _ = surface.update(&EditorMessage::Paste(" after".into()));
        assert_eq!(surface.content(), "before");
    }

    #[test]
    fn editable_surfaces_accept_document_mutations() {
        let mut surface = CodeSurface::new("before", CodeSurfaceConfig::default());
        let _ = surface.update(&EditorMessage::CtrlEnd);
        let _ = surface.update(&EditorMessage::Paste(" after".into()));
        assert_eq!(surface.content(), "before after");
    }

    #[test]
    fn editor_style_uses_resolved_semantic_colors() {
        let editor = ultra_terminal_theme::ThemeLibrary::builtins()
            .resolve("Catppuccin Frappe")
            .expect("built-in theme")
            .editor_palette();
        let style = editor_style(editor, false);
        assert_eq!(style.background, palette::color(editor.background));
        assert_eq!(style.caret_color, palette::color(editor.caret));
        assert_eq!(style.syntax.keyword, palette::color(editor.syntax.keyword));
        assert_eq!(style.selection_color, palette::color(editor.selection));
    }

    #[test]
    fn editor_focus_changes_backgrounds_without_changing_content_semantics() {
        let editor = ultra_terminal_theme::ThemeLibrary::builtins()
            .resolve("Catppuccin Frappe")
            .expect("built-in theme")
            .editor_palette();
        let idle = editor_style(editor, false);
        let focused = editor_style(editor, true);

        assert_ne!(focused.background, idle.background);
        assert_ne!(focused.gutter_background, idle.gutter_background);
        assert_eq!(focused.text_color, idle.text_color);
        assert_eq!(focused.caret_color, idle.caret_color);
        assert_eq!(focused.selection_color, idle.selection_color);
    }

    #[test]
    fn large_embedded_diffs_compose_a_bounded_row_window() {
        let diff = GitDiff {
            path: "large.rs".into(),
            source: crate::git::DiffSource::Unstaged,
            file_header: Vec::new(),
            hunks: vec![DiffHunk {
                old_range: crate::git::LineRange {
                    start: 1,
                    count: 2_000,
                },
                new_range: crate::git::LineRange {
                    start: 1,
                    count: 2_000,
                },
                lines: (1..=2_000)
                    .map(|line| DiffLine {
                        old_line: Some(line),
                        new_line: Some(line),
                        kind: DiffLineKind::Context,
                        text: format!("line {line}"),
                    })
                    .collect(),
                raw: Vec::new(),
                fingerprint: crate::git::GitHunkFingerprint([0; 32]),
            }],
        };
        let rows = diff_document_rows(&diff, false);
        assert!(rows.len() > DIFF_WINDOW_THRESHOLD);
        let items = rows
            .iter()
            .map(|row| crate::ui::virtual_list::VirtualListItem {
                height: match row {
                    DiffDocumentRow::Header(..) => Metrics::DIFF_HUNK_HEADER,
                    DiffDocumentRow::Unified(_) | DiffDocumentRow::SideBySide { .. } => 24.0,
                },
            })
            .collect::<Vec<_>>();
        let plan = crate::ui::virtual_list::VirtualListPlan::resolve(
            &items,
            0.0,
            24_000.0,
            DIFF_WINDOW_HEIGHT,
        );

        assert!(plan.range.len() < 80);
        assert!(plan.leading_space > 0.0);
        assert!(plan.trailing_space > 0.0);
    }
}
