use std::ops::Range;

use iced::advanced::text::Highlighter as _;
use iced::advanced::text::{self, highlighter};
use iced::{Font, font};
use iced_code_editor::{ScopeFontStyle, ScopeRule, ScopeTheme, SyntaxPalette};
use syntect::easy::ScopeRegionIterator;
use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};
use ultra_terminal_theme::{EditorPalette, SyntaxRules};

use crate::{font as terminal_font, palette};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub extension: String,
    pub palette: EditorPalette,
}

impl Settings {
    pub fn for_extension(extension: impl Into<String>) -> Self {
        Self {
            extension: extension.into(),
            palette: palette::editor(),
        }
    }
}

/// The resolved look of one token: the active theme's scope rules for Ultra
/// themes, the semantic syntax categories otherwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Highlight {
    pub color: iced::Color,
    pub font_style: ScopeFontStyle,
}

pub struct SyntectHighlighter {
    settings: Settings,
    palette: SyntaxPalette,
    parse_state: ParseState,
    scope_stack: ScopeStack,
    checkpoints: Vec<(ParseState, ScopeStack)>,
    current_line: usize,
    output: Vec<(Range<usize>, Highlight)>,
}

impl text::Highlighter for SyntectHighlighter {
    type Settings = Settings;
    type Highlight = Highlight;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Highlight)>;

    fn new(settings: &Self::Settings) -> Self {
        build(settings.clone())
    }

    fn update(&mut self, settings: &Self::Settings) {
        if &self.settings != settings {
            *self = build(settings.clone());
        }
    }

    fn change_line(&mut self, line: usize) {
        let index = line.min(self.checkpoints.len().saturating_sub(1));
        if let Some((parse_state, scope_stack)) = self.checkpoints.get(index).cloned() {
            self.parse_state = parse_state;
            self.scope_stack = scope_stack;
            self.checkpoints.truncate(index + 1);
            self.current_line = index;
        }
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        self.output.clear();
        let syntax_set = syntax_set();
        if let Ok(operations) = self.parse_state.parse_line(line, syntax_set) {
            let mut offset = 0;
            for (region, operation) in ScopeRegionIterator::new(&operations, line) {
                let _ = self.scope_stack.apply(operation);
                let end = offset + region.len();
                if end > offset {
                    let style = self.palette.style_for(self.scope_stack.as_slice());
                    self.output.push((
                        offset..end,
                        Highlight {
                            color: style.foreground.unwrap_or(self.palette.plain),
                            font_style: style.font_style,
                        },
                    ));
                }
                offset = end;
            }
        }
        self.current_line += 1;
        self.checkpoints
            .push((self.parse_state.clone(), self.scope_stack.clone()));
        self.output.clone().into_iter()
    }

    fn current_line(&self) -> usize {
        self.current_line
    }
}

pub fn format(highlight: &Highlight) -> highlighter::Format<Font> {
    highlighter::Format {
        color: Some(highlight.color),
        font: Some(Font {
            weight: if highlight.font_style.bold {
                font::Weight::Bold
            } else {
                font::Weight::Normal
            },
            style: if highlight.font_style.italic {
                font::Style::Italic
            } else {
                font::Style::Normal
            },
            ..terminal_font::terminal_font()
        }),
    }
}

pub fn highlighted_line(extension: &str, line: &str) -> Vec<(String, Highlight)> {
    let mut highlighter = SyntectHighlighter::new(&Settings::for_extension(extension));
    highlighter
        .highlight_line(line)
        .map(|(range, highlight)| (line.get(range).unwrap_or_default().to_owned(), highlight))
        .collect()
}

/// The code editor's syntax colours for `editor`, shared by the editor canvas
/// and code previews so both resolve tokens identically.
pub fn syntax_palette(editor: &EditorPalette) -> SyntaxPalette {
    SyntaxPalette {
        plain: palette::color(editor.syntax.plain),
        keyword: palette::color(editor.syntax.keyword),
        string: palette::color(editor.syntax.string),
        comment: palette::color(editor.syntax.comment),
        function: palette::color(editor.syntax.function),
        r#type: palette::color(editor.syntax.r#type),
        number: palette::color(editor.syntax.number),
        punctuation: palette::color(editor.syntax.punctuation),
        markup_heading: palette::color(editor.markup_heading),
        markup_bold: palette::color(editor.markup_bold),
        markup_italic: palette::color(editor.markup_italic),
        markup_code: palette::color(editor.markup_code),
        markup_list: palette::color(editor.markup_list),
        markup_quote: palette::color(editor.markup_quote),
        rules: editor.syntax_rules.map(scope_theme),
    }
}

/// The matcher for a theme's scope rules, built once per palette.
pub fn scope_theme(rules: SyntaxRules) -> &'static ScopeTheme {
    static THEMES: std::sync::Mutex<Vec<(usize, &'static ScopeTheme)>> =
        std::sync::Mutex::new(Vec::new());
    let mut themes = THEMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, theme)) = themes.iter().find(|(id, _)| *id == rules.id()) {
        return theme;
    }
    let theme = ScopeTheme::new(rules.rules().iter().map(|rule| ScopeRule {
        selector: rule.scopes.join(", "),
        foreground: rule.foreground.map(palette::color),
        font_style: rule.font_style.map(|style| ScopeFontStyle {
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
            strikethrough: style.strikethrough,
        }),
    }))
    .unwrap_or_else(|error| panic!("theme scope rules must parse: {error}"));
    themes.push((rules.id(), theme));
    theme
}

fn build(settings: Settings) -> SyntectHighlighter {
    let syntax = iced_code_editor::find_syntax(&settings.extension);
    let parse_state = ParseState::new(syntax);
    let scope_stack = ScopeStack::new();
    SyntectHighlighter {
        palette: syntax_palette(&settings.palette),
        settings,
        checkpoints: vec![(parse_state.clone(), scope_stack.clone())],
        parse_state,
        scope_stack,
        current_line: 0,
        output: Vec::new(),
    }
}

fn syntax_set() -> &'static SyntaxSet {
    iced_code_editor::shared_syntax_set()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "ultra-themes")]
    use syntect::parsing::Scope;
    use ultra_terminal_theme::ThemeLibrary;
    #[cfg(feature = "ultra-themes")]
    use ultra_terminal_theme::{TokenRule, UltraPalette};

    #[cfg(feature = "ultra-themes")]
    const RUST_SAMPLE: &str = include_str!("../tests/fixtures/syntax_sample.rs");

    /// Highlights `source` line by line with one highlighter, as the editor
    /// does, returning `(line, trimmed segment, highlight)`.
    fn highlight_source(extension: &str, source: &str) -> Vec<(usize, String, Highlight)> {
        let mut highlighter = SyntectHighlighter::new(&Settings::for_extension(extension));
        let mut spans = Vec::new();
        for (index, line) in source.lines().enumerate() {
            let line = format!("{line}\n");
            for (range, highlight) in highlighter.highlight_line(&line).collect::<Vec<_>>() {
                let text = line.get(range).unwrap_or_default().trim();
                if !text.is_empty() {
                    spans.push((index, text.to_owned(), highlight));
                }
            }
        }
        spans
    }

    #[cfg(feature = "ultra-themes")]
    fn rule<'a>(palette: UltraPalette, name: &str) -> &'a TokenRule {
        palette
            .tokens()
            .token_rules()
            .iter()
            .find(|rule| rule.name == name)
            .unwrap_or_else(|| panic!("{} has no rule {name:?}", palette.theme_name()))
    }

    /// Code in each Ultra theme is coloured and styled by the TextMate rule
    /// its scope selects, not by a coarse category: operators, parameters,
    /// constants, escapes and `self` each get their own rule.
    #[test]
    #[cfg(feature = "ultra-themes")]
    fn ultra_themes_style_rust_by_their_scope_rules() {
        // (line, segment, rule that must style it)
        let expectations: &[(usize, &str, &str)] = &[
            (0, "Line comment", "Comment"),
            (1, "Doc comment", "Documentation comment"),
            (2, "use", "Storage and modifier"),
            (5, "struct", "Storage and modifier"),
            (5, "Pane", "Type and class"),
            (6, "title", "Variable"),
            (9, "LIMIT", "Constant"),
            (9, "=", "Operator"),
            (9, "42", "Number and boolean"),
            (12, "fn", "Storage and modifier"),
            (12, "describe", "Function declaration"),
            (12, "command", "Parameter"),
            (13, "*", "Operator"),
            (14, "self", "Language variable"),
            (14, "\\n", "String escape and interpolation"),
            (15, "match", "Keyword"),
            (16, "=>", "Operator"),
            (16, "Create a new tab.", "String"),
        ];
        for palette in UltraPalette::ALL {
            palette::with_theme(palette.theme().resolve(), || {
                let spans = highlight_source("rs", RUST_SAMPLE);
                for (line, segment, rule_name) in expectations {
                    let (_, _, highlight) = spans
                        .iter()
                        .find(|(index, text, _)| index == line && text == segment)
                        .unwrap_or_else(|| panic!("no span {segment:?} on line {line}"));
                    let rule = rule(palette, rule_name);
                    let name = palette.theme_name();
                    assert_eq!(
                        Some(highlight.color),
                        rule.foreground.map(palette::color),
                        "{name}: {segment:?} should use rule {rule_name:?}"
                    );
                    if let Some(style) = rule.font_style {
                        assert_eq!(
                            (highlight.font_style.italic, highlight.font_style.bold),
                            (style.italic, style.bold),
                            "{name}: {segment:?} should be styled like rule {rule_name:?}"
                        );
                    }
                }
            });
        }
    }

    /// Every selector of every Ultra rule resolves to that rule's colour and
    /// font style, so no rule is shadowed or lost in matching.
    #[test]
    #[cfg(feature = "ultra-themes")]
    fn every_ultra_rule_selector_resolves_to_its_rule() {
        for palette in UltraPalette::ALL {
            let rules = palette.syntax_rules();
            let matcher = scope_theme(rules);
            for rule in rules.rules() {
                for selector in &rule.scopes {
                    let stack: Vec<Scope> = std::iter::once("source.test")
                        .chain(selector.split_whitespace())
                        .map(|scope| Scope::new(scope).unwrap())
                        .collect();
                    let style = matcher.style_for(&stack);
                    let name = palette.theme_name();
                    if let Some(foreground) = rule.foreground {
                        assert_eq!(
                            style.foreground,
                            Some(palette::color(foreground)),
                            "{name}: {selector:?} lost rule {:?}",
                            rule.name
                        );
                    }
                    if let Some(font) = rule.font_style {
                        let resolved = style.font_style;
                        assert_eq!(
                            (
                                resolved.bold,
                                resolved.italic,
                                resolved.underline,
                                resolved.strikethrough
                            ),
                            (font.bold, font.italic, font.underline, font.strikethrough),
                            "{name}: {selector:?} lost the style of rule {:?}",
                            rule.name
                        );
                    }
                }
            }
        }
    }

    /// Across languages, Ultra themes paint code only with their rule colours
    /// or the plain editor foreground, and never through the fallback
    /// categories, and each sample shows a real spread of rules.
    #[test]
    #[cfg(feature = "ultra-themes")]
    fn ultra_themes_paint_every_language_from_their_rules() {
        let samples: &[(&str, &str)] = &[
            ("rs", RUST_SAMPLE),
            (
                "ts",
                "import { x } from \"y\";\n// note\nexport class A<T> {\n  private n = 4;\n  run(arg: string): void { this.n += 1; }\n}\n",
            ),
            (
                "py",
                "# note\n@decorator\ndef run(arg, *rest):\n    \"\"\"Doc.\"\"\"\n    return self.value + 1 if arg else None\n",
            ),
            (
                "sh",
                "# note\nexport NAME=\"$HOME/x\"\nif [ -f \"$1\" ]; then\n  grep -n --color foo | wc -l > out.txt\nfi\n",
            ),
            (
                "json",
                "{\n  \"name\": \"ultra\",\n  \"count\": 3,\n  \"ok\": true\n}\n",
            ),
            (
                "md",
                "# Heading\n\nSome **bold** and *italic* with `code`.\n\n- item\n> quote\n[link](https://example.com)\n",
            ),
            // Languages syntect's defaults lack, resolved the way the
            // language registry hands them to the editor: by grammar name.
            (
                "TOML",
                "# note\n[package]\nname = \"ultra\"\nversion = \"0.4.0\"\nfast = true\njobs = 4\n",
            ),
            (
                "YAML",
                "# note\nname: ultra\njobs:\n  build:\n    steps: [1, 2]\n    enabled: true\n",
            ),
            (
                "TypeScriptReact",
                "// note\nexport function App(props: { n: number }) {\n  return <div className=\"x\">{props.n + 1}</div>;\n}\n",
            ),
            (
                "Dockerfile",
                "# note\nFROM rust:1.90 AS build\nARG MODE=release\nRUN cargo build --release\nCOPY . /app\n",
            ),
        ];
        for palette in UltraPalette::ALL {
            let resolved = palette.theme().resolve();
            let editor = resolved.editor_palette();
            assert!(
                syntax_palette(&editor).rules.is_some(),
                "{} must colour code from its scope rules",
                palette.theme_name()
            );
            let mut allowed: Vec<iced::Color> = palette
                .tokens()
                .token_rules()
                .iter()
                .filter_map(|rule| rule.foreground.map(palette::color))
                .collect();
            allowed.push(palette::color(editor.syntax.plain));
            palette::with_theme(resolved, || {
                for (extension, source) in samples {
                    let spans = highlight_source(extension, source);
                    let mut colors: Vec<iced::Color> = Vec::new();
                    for (line, text, highlight) in &spans {
                        assert!(
                            allowed.contains(&highlight.color),
                            "{} {extension} line {line}: {text:?} has a colour outside its rules",
                            palette.theme_name()
                        );
                        if !colors.contains(&highlight.color) {
                            colors.push(highlight.color);
                        }
                    }
                    assert!(
                        colors.len() >= 3,
                        "{} {extension}: only {} colours; highlighting collapsed",
                        palette.theme_name(),
                        colors.len()
                    );
                }
            });
        }
    }

    /// Themes without scope rules keep the semantic categories.
    #[test]
    fn themes_without_rules_use_their_syntax_colours() {
        let theme = ThemeLibrary::builtins().resolve("One Dark").unwrap();
        let editor = theme.editor_palette();
        assert!(editor.syntax_rules.is_none());
        palette::with_theme(theme, || {
            let spans = highlight_source("rs", "// note\nfn main() { match x {} }\n");
            let comment = spans.iter().find(|(_, text, _)| text == "note").unwrap();
            assert_eq!(comment.2.color, palette::color(editor.syntax.comment));
            let keyword = spans.iter().find(|(_, text, _)| text == "match").unwrap();
            assert_eq!(keyword.2.color, palette::color(editor.syntax.keyword));
        });
    }

    #[test]
    fn changing_a_line_rewinds_multiline_parse_state() {
        let theme = ThemeLibrary::builtins().resolve("One Dark").unwrap();
        let comment = palette::color(theme.editor_palette().syntax.comment);
        palette::with_theme(theme, || {
            let mut highlighter = SyntectHighlighter::new(&Settings::for_extension("rs"));
            let _ = highlighter.highlight_line("/* start\n").collect::<Vec<_>>();
            let second = highlighter.highlight_line("inside\n").collect::<Vec<_>>();
            assert!(second.iter().any(|(_, token)| token.color == comment));
            highlighter.change_line(0);
            assert_eq!(highlighter.current_line(), 0);
            let plain = highlighter
                .highlight_line("let value = 1;\n")
                .collect::<Vec<_>>();
            assert!(plain.iter().all(|(_, token)| token.color != comment));
        });
    }
}
