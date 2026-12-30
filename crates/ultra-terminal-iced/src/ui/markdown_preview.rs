//! Render fenced code with the same grammar, scope rules and font as the editor.
use crate::{palette, syntax};
use iced::advanced::text::Highlighter as _;
use iced::widget::{column, container, markdown, rich_text, scrollable, text};
use iced::{Element, Length};
use std::cell::RefCell;
use std::rc::Rc;
use ultra_terminal_theme::EditorPalette;

type Line = Rc<[text::Span<'static>]>;

pub struct MarkdownPreview {
    content: markdown::Content,
    cache: RefCell<Option<Cache>>,
}

struct Cache {
    editor: EditorPalette,
    font: iced::Font,
    blocks: Vec<Vec<Line>>,
    next: usize,
}

impl MarkdownPreview {
    pub fn parse(body: &str) -> Self {
        Self {
            content: markdown::Content::parse(body),
            cache: RefCell::default(),
        }
    }

    pub fn view(&self, settings: markdown::Settings) -> Element<'_, markdown::Uri> {
        let editor = palette::editor();
        let font = settings.style.code_block_font;
        // Content is immutable and view_with visits fences in document order,
        // including nested lists. Reuse spans across redraws until the theme,
        // font or document changes.
        let mut cache = self.cache.borrow_mut();
        if cache
            .as_ref()
            .is_none_or(|c| c.editor != editor || c.font != font)
        {
            *cache = Some(Cache {
                editor,
                font,
                blocks: Vec::new(),
                next: 0,
            });
        }
        cache.as_mut().unwrap().next = 0;
        drop(cache);
        markdown::view_with(self.content.items(), settings, self)
    }
}

impl<'a> markdown::Viewer<'a, markdown::Uri> for MarkdownPreview {
    fn on_link_click(url: markdown::Uri) -> markdown::Uri {
        url
    }

    fn code_block(
        &self,
        settings: markdown::Settings,
        language: Option<&'a str>,
        code: &'a str,
        _lines: &'a [markdown::Text],
    ) -> Element<'a, markdown::Uri> {
        let mut cache = self.cache.borrow_mut();
        let cache = cache
            .as_mut()
            .expect("preview initializes its theme before rendering");
        let index = cache.next;
        cache.next += 1;
        if index == cache.blocks.len() {
            cache.blocks.push(highlight(language, code, cache.editor));
        }
        let rows = column(cache.blocks[index].iter().map(|line| {
            rich_text(line.clone())
                .font(cache.font)
                .size(settings.code_size)
                .into()
        }));
        let editor = cache.editor;
        container(
            scrollable(container(rows).padding(settings.code_size))
                .direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::default()
                        .width(settings.code_size / 2)
                        .scroller_width(settings.code_size / 2),
                ))
                .style(palette::scrollable),
        )
        .width(Length::Fill)
        .padding(settings.code_size / 4)
        .style(move |_| container::Style {
            background: Some(palette::color(editor.background).into()),
            text_color: Some(palette::color(editor.foreground)),
            border: settings.style.inline_code_highlight.border,
            ..Default::default()
        })
        .into()
    }
}

fn highlight(language: Option<&str>, code: &str, editor: EditorPalette) -> Vec<Line> {
    let tag = language
        .unwrap_or_default()
        .split([',', ' ', '\t'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let extension = match tag.as_str() {
        "bash" | "shell" | "zsh" => "sh",
        "typescript" => "ts",
        "" => "text",
        other => other,
    };
    let mut highlighter = syntax::SyntectHighlighter::new(&syntax::Settings {
        extension: extension.to_owned(),
        palette: editor,
    });
    code.lines()
        .map(|line| {
            let mut spans = Vec::new();
            // Syntect's newline grammars need the terminator to end comments.
            // The column already separates rows, so never draw the terminator.
            let source = format!("{line}\n");
            for (range, token) in highlighter.highlight_line(&source) {
                let fragment = source[range].trim_end_matches('\n');
                if fragment.is_empty() {
                    continue;
                }
                let mut span = text::Span::new(fragment.to_owned())
                    .color(token.color)
                    .underline(token.font_style.underline)
                    .strikethrough(token.font_style.strikethrough);
                span.font = syntax::format(&token).font;
                spans.push(span);
            }
            if spans.is_empty() {
                spans.push(text::Span::new(line.to_owned()));
            }
            Rc::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ultra_terminal_theme::ThemeLibrary;

    #[test]
    fn nested_fences_follow_theme_changes_without_reparsing_markdown() {
        let preview = MarkdownPreview::parse(
            "1. Steps\n\n   ```bash\n   # note\n   echo \"hello\"\n   ```\n\n```rust\nfn main() {}\n```\n",
        );
        let render = || {
            drop(preview.view(palette::markdown_settings()));
            let cache = preview.cache.borrow();
            let cache = cache.as_ref().unwrap();
            assert_eq!(cache.blocks.len(), 2);
            let shell = &cache.blocks[0];
            let expected = syntax::highlighted_line("sh", "echo \"hello\"\n");
            let actual: Vec<_> = shell[1]
                .iter()
                .map(|span| (span.text.to_string(), span.color))
                .collect();
            let expected: Vec<_> = expected
                .into_iter()
                .filter_map(|(text, token)| {
                    let s = text.trim_end_matches('\n');
                    (!s.is_empty()).then(|| (s.to_owned(), Some(token.color)))
                })
                .collect();
            assert_eq!(actual, expected);
            cache.blocks[1][0].clone()
        };
        let first = palette::with_theme(
            ThemeLibrary::builtins()
                .resolve(if cfg!(feature = "ultra-themes") {
                    "Ultra Vivid"
                } else {
                    "One Dark"
                })
                .unwrap(),
            || {
                let line = render();
                assert!(Rc::ptr_eq(&line, &render()));
                line
            },
        );
        let second = palette::with_theme(
            ThemeLibrary::builtins()
                .resolve("Catppuccin Mocha")
                .unwrap(),
            render,
        );
        assert_ne!(first[0].color, second[0].color);
    }

    #[test]
    fn unknown_and_untagged_fences_preserve_indentation_blank_lines_and_unicode() {
        for tag in [None, Some("unknown-language")] {
            let rows = highlight(tag, "  café\n\n    λ\n", palette::editor());
            let lines: Vec<String> = rows
                .iter()
                .map(|row| row.iter().map(|span| span.text.as_ref()).collect())
                .collect();
            assert_eq!(lines, ["  café", "", "    λ"]);
        }
    }
}
