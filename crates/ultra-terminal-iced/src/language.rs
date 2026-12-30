use std::path::Path;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LanguageId(pub String);

impl LanguageId {
    pub const MARKDOWN: &'static str = "markdown";
    pub const PLAIN_TEXT: &'static str = "plain-text";

    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageDefinition {
    pub id: LanguageId,
    pub label: String,
    pub aliases: Vec<String>,
    pub extensions: Vec<String>,
    pub syntax: String,
    pub markdown_preview: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "language", rename_all = "kebab-case")]
pub enum LanguageSelection {
    #[default]
    AutoDetect,
    Explicit(LanguageId),
    PlainText,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveLanguage {
    pub definition: LanguageDefinition,
    pub selection: LanguageSelection,
    pub detected: LanguageDefinition,
}

impl EffectiveLanguage {
    pub fn is_auto_detected(&self) -> bool {
        matches!(self.selection, LanguageSelection::AutoDetect)
    }

    pub fn supports_markdown_preview(&self) -> bool {
        self.definition.markdown_preview
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontMatterFormat {
    Yaml,
    Toml,
}

impl FrontMatterFormat {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontMatter {
    pub format: FrontMatterFormat,
    pub source: String,
    pub body: String,
    pub first_body_line: usize,
}

pub struct LanguageRegistry {
    definitions: Vec<LanguageDefinition>,
}

impl LanguageRegistry {
    pub fn global() -> &'static Self {
        static REGISTRY: OnceLock<LanguageRegistry> = OnceLock::new();
        REGISTRY.get_or_init(Self::build)
    }

    pub fn definitions(&self) -> &[LanguageDefinition] {
        &self.definitions
    }

    pub fn definition(&self, id: &LanguageId) -> Option<&LanguageDefinition> {
        self.definitions.iter().find(|language| language.id == *id)
    }

    pub fn detect(&self, path: &Path) -> LanguageDefinition {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        // Grammars also list whole file names (`Dockerfile`, `Makefile`) as
        // extensions; fall back to the file name when no extension matches.
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        [extension, file_name]
            .into_iter()
            .filter(|candidate| !candidate.is_empty())
            .find_map(|candidate| {
                self.definitions.iter().find(|language| {
                    language
                        .extensions
                        .iter()
                        .any(|known| known.eq_ignore_ascii_case(candidate))
                })
            })
            .cloned()
            .unwrap_or_else(|| self.plain_text().clone())
    }

    pub fn resolve(&self, path: &Path, selection: &LanguageSelection) -> EffectiveLanguage {
        let detected = self.detect(path);
        let (definition, resolved_selection) = match selection {
            LanguageSelection::AutoDetect => (detected.clone(), LanguageSelection::AutoDetect),
            LanguageSelection::PlainText => {
                (self.plain_text().clone(), LanguageSelection::PlainText)
            }
            LanguageSelection::Explicit(id) => self
                .definition(id)
                .cloned()
                .map(|language| (language, LanguageSelection::Explicit(id.clone())))
                .unwrap_or_else(|| (detected.clone(), LanguageSelection::AutoDetect)),
        };
        EffectiveLanguage {
            definition,
            selection: resolved_selection,
            detected,
        }
    }

    pub fn plain_text(&self) -> &LanguageDefinition {
        self.definition(&LanguageId(LanguageId::PLAIN_TEXT.to_owned()))
            .expect("Plain Text language must be registered")
    }

    fn build() -> Self {
        let syntax_set = two_face::syntax::extra_newlines();
        let mut definitions = syntax_set
            .syntaxes()
            .iter()
            // Hidden grammars are helpers other grammars embed (Git Common,
            // Cargo Build Results, …), not languages a file is written in.
            .filter(|syntax| !syntax.hidden)
            .map(|syntax| {
                let label = syntax.name.clone();
                let mut extensions = syntax
                    .file_extensions
                    .iter()
                    .map(|extension| extension.to_ascii_lowercase())
                    .collect::<Vec<_>>();
                let id = if label.eq_ignore_ascii_case("Plain Text") {
                    LanguageId::PLAIN_TEXT.to_owned()
                } else if label.to_ascii_lowercase().contains("markdown") {
                    LanguageId::MARKDOWN.to_owned()
                } else {
                    stable_slug(&label)
                };
                if id == LanguageId::MARKDOWN {
                    for extension in ["md", "markdown", "mkd", "mkdn", "mdown", "mdc"] {
                        if !extensions.iter().any(|candidate| candidate == extension) {
                            extensions.push(extension.to_owned());
                        }
                    }
                    extensions.retain(|extension| extension != "mdx");
                }
                LanguageDefinition {
                    id: LanguageId(id),
                    label: if label.to_ascii_lowercase().contains("markdown") {
                        "Markdown".to_owned()
                    } else {
                        label.clone()
                    },
                    aliases: vec![label.to_ascii_lowercase()],
                    extensions,
                    // The exact grammar name, so `iced_code_editor::find_syntax`
                    // resolves this language even when it has no extension or
                    // shares one with another grammar.
                    syntax: syntax.name.clone(),
                    markdown_preview: label.to_ascii_lowercase().contains("markdown"),
                }
            })
            .collect::<Vec<_>>();

        definitions.sort_by(|left, right| left.label.cmp(&right.label));
        definitions.dedup_by(|left, right| left.id == right.id);
        Self { definitions }
    }
}

pub fn extract_front_matter(content: &str) -> Option<FrontMatter> {
    let first_end = content.find('\n').unwrap_or(content.len());
    let first = content[..first_end].trim_end_matches('\r');
    let format = match first {
        "---" => FrontMatterFormat::Yaml,
        "+++" => FrontMatterFormat::Toml,
        _ => return None,
    };
    let delimiter = first;
    let mut offset = if first_end < content.len() {
        first_end + 1
    } else {
        first_end
    };
    let mut line_number = 1;
    while offset <= content.len() {
        let next = content[offset..]
            .find('\n')
            .map(|relative| offset + relative)
            .unwrap_or(content.len());
        if content[offset..next].trim_end_matches('\r') == delimiter {
            let body_start = if next < content.len() { next + 1 } else { next };
            return Some(FrontMatter {
                format,
                source: content[..next].to_owned() + if next < content.len() { "\n" } else { "" },
                body: content[body_start..].to_owned(),
                first_body_line: line_number + 1,
            });
        }
        if next == content.len() {
            break;
        }
        offset = next + 1;
        line_number += 1;
    }
    None
}

fn stable_slug(label: &str) -> String {
    let slug = label
        .chars()
        .flat_map(char::to_lowercase)
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect::<String>();
    slug.split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn markdown_extensions_include_mdc_but_not_mdx_preview() {
        let registry = LanguageRegistry::global();
        for extension in ["md", "markdown", "mkd", "mkdn", "mdown", "mdc"] {
            let detected = registry.detect(&PathBuf::from(format!("notes.{extension}")));
            assert_eq!(detected.id.0, LanguageId::MARKDOWN);
            assert!(detected.markdown_preview);
        }
        let mdx = registry.detect(Path::new("component.mdx"));
        assert!(!mdx.markdown_preview);
    }

    /// Every language the picker offers must reach a real grammar in the
    /// editor. Before the editor shared two-face's grammars, TOML, TypeScript
    /// and others were listed here but silently highlighted as plain text.
    #[test]
    fn every_listed_language_highlights_with_its_own_grammar_in_the_editor() {
        let plain = iced_code_editor::shared_syntax_set().find_syntax_plain_text();
        let mismatched: Vec<String> = LanguageRegistry::global()
            .definitions()
            .iter()
            .filter(|definition| definition.id.0 != LanguageId::PLAIN_TEXT)
            .filter_map(|definition| {
                let grammar = iced_code_editor::find_syntax(&definition.syntax);
                (std::ptr::eq(grammar, plain) || grammar.name != definition.syntax).then(|| {
                    format!(
                        "{} (syntax \"{}\") -> {}",
                        definition.label, definition.syntax, grammar.name
                    )
                })
            })
            .collect();
        assert!(mismatched.is_empty(), "{mismatched:#?}");
    }

    /// `find_syntax` tries grammar names before extensions. Where a file
    /// extension is spelled like another grammar's name (`.C` for C++ vs the
    /// `C` grammar), the result must still match plain extension lookup, so
    /// callers that pass a file's extension never get a different grammar.
    #[test]
    fn grammar_names_never_shadow_extension_lookup() {
        let syntax_set = iced_code_editor::shared_syntax_set();
        let shadowed: Vec<String> = syntax_set
            .syntaxes()
            .iter()
            .flat_map(|syntax| syntax.file_extensions.iter())
            .filter(|extension| syntax_set.find_syntax_by_name(extension).is_some())
            .filter_map(|extension| {
                let by_extension = syntax_set.find_syntax_by_extension(extension)?;
                let resolved = iced_code_editor::find_syntax(extension);
                (resolved.name != by_extension.name).then(|| {
                    format!(
                        "{extension}: find_syntax -> {}, extension lookup -> {}",
                        resolved.name, by_extension.name
                    )
                })
            })
            .collect();
        assert!(shadowed.is_empty(), "{shadowed:#?}");
    }

    #[test]
    fn common_config_and_web_files_get_their_grammar() {
        for (file, grammar) in [
            ("Cargo.toml", "TOML"),
            ("app.ts", "TypeScript"),
            ("view.tsx", "TypeScriptReact"),
            ("Dockerfile", "Dockerfile"),
            ("config.yaml", "YAML"),
            ("main.rs", "Rust"),
            ("Program.fs", "F#"),
            ("data.csv", "Separated Values"),
        ] {
            let definition = LanguageRegistry::global().detect(Path::new(file));
            assert_eq!(
                iced_code_editor::find_syntax(&definition.syntax).name,
                grammar,
                "{file}"
            );
        }
    }

    #[test]
    fn stale_explicit_language_falls_back_to_auto_detect() {
        let effective = LanguageRegistry::global().resolve(
            Path::new("README.md"),
            &LanguageSelection::Explicit(LanguageId("removed-language".to_owned())),
        );
        assert!(effective.is_auto_detected());
        assert_eq!(effective.definition.id.0, LanguageId::MARKDOWN);
    }

    #[test]
    fn front_matter_requires_a_leading_closed_block() {
        let yaml = extract_front_matter("---\ntitle: Hello\n---\n# Body\n").unwrap();
        assert_eq!(yaml.format, FrontMatterFormat::Yaml);
        assert_eq!(yaml.source, "---\ntitle: Hello\n---\n");
        assert_eq!(yaml.body, "# Body\n");
        assert_eq!(yaml.first_body_line, 3);

        let toml = extract_front_matter("+++\ntitle = \"Hello\"\n+++\nBody").unwrap();
        assert_eq!(toml.format, FrontMatterFormat::Toml);
        assert!(extract_front_matter("Text\n---\ntitle: no\n---\n").is_none());
        assert!(extract_front_matter("---\ntitle: open\n").is_none());
    }
}
