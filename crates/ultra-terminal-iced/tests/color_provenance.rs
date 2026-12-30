//! Colour provenance: Ultra Terminal paints only colours that come from the
//! active theme.
//!
//! This test parses the application's sources (this crate and
//! `ultra-terminal-core`) and finds every place that creates or derives a
//! colour: colour constructors and constants, colour struct literals, hex
//! colour strings, and colour arithmetic (`blend`, `mix`, alpha changes).
//! Each site must be on [`ALLOWED`] with the reason it is not an invented
//! colour: it converts a theme role from one type to another, it is terminal
//! or web *content* (colours a program or page asked for), or it is a
//! derivation from theme colours only. Anything else fails, so a new
//! hard-coded colour cannot land unreviewed.
//!
//! Gradients are never allowed: the design system permits no gradients in
//! product UI.
//!
//! The companion runtime tests (`palette::tests::*provenance*`) check the
//! other half: every colour the style functions produce for each Ultra theme
//! is one of that theme's resolved colours.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use syn::{
    Attribute, Expr, ExprCall, ExprMethodCall, ExprPath, ExprStruct, ImplItemFn, ItemConst, ItemFn,
    ItemMod, ItemStatic, Lit, LitStr, Macro, visit::Visit,
};

/// Every allowed colour site: `(file, enclosing item, kind, count, reason)`.
/// `file` is relative to `crates/`.
const ALLOWED: &[(&str, &str, Kind, usize, &str)] = &[
    // --- The bridge from resolved theme roles to renderer colours.
    (
        "ultra-terminal-iced/src/palette.rs",
        "color",
        Kind::Constructor,
        1,
        "the single Rgba -> iced::Color conversion for theme roles",
    ),
    (
        "ultra-terminal-iced/src/palette.rs",
        "preview_surface",
        Kind::StructLiteral,
        1,
        "theme role -> native preview surface colour conversion",
    ),
    (
        "ultra-terminal-iced/src/palette.rs",
        "rgb",
        Kind::Constructor,
        1,
        "theme role -> terminal Rgb conversion",
    ),
    (
        "ultra-terminal-iced/src/terminal_canvas.rs",
        "rgb",
        Kind::Constructor,
        1,
        "terminal Rgb (theme role or program content) -> iced::Color conversion",
    ),
    (
        "ultra-terminal-iced/src/native_caret.rs",
        "display_color",
        Kind::Constructor,
        2,
        "theme caret colour -> NSColor for the Core Animation caret layer",
    ),
    (
        "ultra-terminal-iced/src/preview_bridge.rs",
        "surface_color",
        Kind::Constructor,
        1,
        "theme surface colour -> NSColor behind a web preview",
    ),
    // --- Derivations from theme colours only.
    (
        "ultra-terminal-iced/src/palette.rs",
        "animated_toggle_button",
        Kind::Derivation,
        1,
        "toggle animation frames between two exact theme-role endpoints",
    ),
    (
        "ultra-terminal-iced/src/palette.rs",
        "blend_background",
        Kind::Derivation,
        3,
        "toggle animation fades or crosses between two theme-role backgrounds",
    ),
    (
        "ultra-terminal-iced/src/palette.rs",
        "blend_color",
        Kind::StructLiteral,
        1,
        "toggle animation interpolation between two theme-role colours",
    ),
    (
        "ultra-terminal-iced/src/palette.rs",
        "ensure_contrast",
        Kind::Derivation,
        1,
        "custom-theme legibility repair toward the theme's own lightest/darkest ink \
         (a no-op for the Ultra themes; see palette tests)",
    ),
    // --- Terminal content: colours a program running in the terminal asked
    // for (xterm 256-colour cube, 24-bit colour, SGR dim), and the selection
    // composited over them using the theme's selection and inks.
    (
        "ultra-terminal-core/src/scene.rs",
        "ansi_256",
        Kind::Constructor,
        3,
        "xterm 256-colour cube and grey ramp requested by programs (indices 16-255)",
    ),
    (
        "ultra-terminal-core/src/scene.rs",
        "map_color",
        Kind::Constructor,
        1,
        "24-bit colour requested by a program",
    ),
    (
        "ultra-terminal-core/src/scene.rs",
        "blend",
        Kind::Constructor,
        1,
        "mix of two cell colours (SGR dim)",
    ),
    (
        "ultra-terminal-core/src/scene.rs",
        "build_scene",
        Kind::Derivation,
        1,
        "SGR dim: cell foreground mixed toward its own background",
    ),
    (
        "ultra-terminal-iced/src/terminal_canvas.rs",
        "mix_rgb",
        Kind::Constructor,
        1,
        "mix of two terminal cell / theme colours",
    ),
    (
        "ultra-terminal-iced/src/terminal_canvas.rs",
        "terminal_selection_color",
        Kind::Derivation,
        2,
        "selection = theme selection over the cell, stepped toward the theme's own inks",
    ),
    (
        "ultra-terminal-iced/src/terminal_canvas.rs",
        "resolved_cell_colors",
        Kind::Derivation,
        1,
        "SGR dim: cell foreground mixed toward its own background",
    ),
    // --- Web content.
    (
        "ultra-terminal-iced/src/preview_bridge.rs",
        "resolved_page_canvas_color",
        Kind::StructLiteral,
        1,
        "a web page's own background composited over the theme surface",
    ),
    // --- UI fixture documents (content, not UI colours): web pages and an SVG
    // shown in Preview tabs, and a custom-theme JSON for the theme importer.
    (
        "ultra-terminal-iced/src/fixture.rs",
        "create_preview_tabs_and_web_surfaces_fixture",
        Kind::HexString,
        2,
        "HTML/SVG documents opened in Preview fixture tabs",
    ),
    (
        "ultra-terminal-iced/src/fixture.rs",
        "create_ultra_dusk_theme_system_fixture",
        Kind::HexString,
        1,
        "HTML document opened in the theme-system Preview fixture",
    ),
    (
        "ultra-terminal-iced/src/fixture.rs",
        "prepare_preferences_command_configuration",
        Kind::HexString,
        27,
        "custom-theme JSON document used by the theme import fixture",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// A colour constructor, constant or conversion call.
    Constructor,
    /// A colour struct literal (`Color { .. }`, `Rgba { .. }`, ...).
    StructLiteral,
    /// A `#rrggbb` string literal.
    HexString,
    /// Colour arithmetic: blends, mixes, alpha changes.
    Derivation,
    /// A gradient. Never allowed.
    Gradient,
}

/// Colour types whose struct literals create a colour.
const COLOR_TYPES: [&str; 4] = ["Color", "Rgba", "Rgb", "PreviewSurfaceColor"];
/// Constructor and constant names on those types.
const COLOR_CONSTRUCTORS: [&str; 10] = [
    "from_rgb",
    "from_rgb8",
    "from_rgba",
    "from_rgba8",
    "from_linear_rgba",
    "new",
    "rgb",
    "BLACK",
    "WHITE",
    "from_hex",
];
/// Method and function names that derive a new colour from others.
const DERIVATIONS: [&str; 8] = [
    "blend",
    "mix_rgb",
    "with_alpha",
    "scale_alpha",
    "blend_color",
    "lighten",
    "darken",
    "mix",
];

#[derive(Debug)]
struct Finding {
    file: String,
    item: String,
    kind: Kind,
    line: usize,
    what: String,
}

struct Scanner<'a> {
    file: &'a str,
    item: Vec<String>,
    findings: Vec<Finding>,
}

fn is_test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let path = attr.path();
        if path.is_ident("test") {
            return true;
        }
        if path.is_ident("cfg") {
            let tokens = attr
                .meta
                .require_list()
                .map(|list| list.tokens.to_string())
                .unwrap_or_default();
            return tokens == "test" || tokens.starts_with("any (test");
        }
        false
    })
}

impl Scanner<'_> {
    fn record(&mut self, kind: Kind, span: proc_macro2::Span, what: impl Into<String>) {
        self.findings.push(Finding {
            file: self.file.to_owned(),
            item: self
                .item
                .last()
                .cloned()
                .unwrap_or_else(|| "<module>".into()),
            kind,
            line: span.start().line,
            what: what.into(),
        });
    }

    fn check_path(&mut self, path: &syn::Path, span: proc_macro2::Span) -> bool {
        let segments: Vec<String> = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        let joined = segments.join("::");
        if segments
            .iter()
            .any(|segment| segment.to_ascii_lowercase().contains("gradient"))
        {
            self.record(Kind::Gradient, span, joined);
            return true;
        }
        if let [.., ty, name] = segments.as_slice() {
            if COLOR_TYPES.contains(&ty.as_str()) && COLOR_CONSTRUCTORS.contains(&name.as_str()) {
                self.record(Kind::Constructor, span, joined);
                return true;
            }
            if name.starts_with("colorWith") || name.starts_with("colorUsing") {
                self.record(Kind::Constructor, span, joined);
                return true;
            }
        }
        false
    }

    fn check_hex(&mut self, value: &str, span: proc_macro2::Span) {
        let bytes = value.as_bytes();
        let has_hex = bytes
            .windows(7)
            .any(|window| window[0] == b'#' && window[1..].iter().all(u8::is_ascii_hexdigit));
        if has_hex {
            let preview: String = value.chars().take(40).collect();
            self.record(Kind::HexString, span, preview);
        }
    }
}

impl Scanner<'_> {
    /// Non-expression macro bodies (`json!({ .. })`, ...): look at every
    /// string literal, however deeply nested.
    fn scan_tokens(&mut self, tokens: proc_macro2::TokenStream) {
        for token in tokens {
            match token {
                proc_macro2::TokenTree::Group(group) => self.scan_tokens(group.stream()),
                proc_macro2::TokenTree::Literal(literal) => {
                    if let Ok(Lit::Str(text)) = syn::parse_str::<Lit>(&literal.to_string()) {
                        self.check_hex(&text.value(), literal.span());
                    }
                }
                _ => {}
            }
        }
    }
}

impl<'ast> Visit<'ast> for Scanner<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !is_test_only(&node.attrs) {
            syn::visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if is_test_only(&node.attrs) {
            return;
        }
        self.item.push(node.sig.ident.to_string());
        syn::visit::visit_item_fn(self, node);
        self.item.pop();
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if is_test_only(&node.attrs) {
            return;
        }
        self.item.push(node.sig.ident.to_string());
        syn::visit::visit_impl_item_fn(self, node);
        self.item.pop();
    }

    fn visit_item_const(&mut self, node: &'ast ItemConst) {
        if is_test_only(&node.attrs) {
            return;
        }
        self.item.push(node.ident.to_string());
        syn::visit::visit_item_const(self, node);
        self.item.pop();
    }

    fn visit_item_static(&mut self, node: &'ast ItemStatic) {
        if is_test_only(&node.attrs) {
            return;
        }
        self.item.push(node.ident.to_string());
        syn::visit::visit_item_static(self, node);
        self.item.pop();
    }

    fn visit_expr_path(&mut self, node: &'ast ExprPath) {
        let span = node
            .path
            .segments
            .last()
            .map(|segment| segment.ident.span())
            .unwrap_or_else(proc_macro2::Span::call_site);
        self.check_path(&node.path, span);
        syn::visit::visit_expr_path(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(path) = node.func.as_ref() {
            let segments: Vec<String> = path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect();
            if let [single] = segments.as_slice() {
                let span = path.path.segments[0].ident.span();
                if COLOR_TYPES.contains(&single.as_str()) {
                    // Tuple-struct colour, e.g. `Rgb(r, g, b)`.
                    self.record(Kind::Constructor, span, single.clone());
                } else if DERIVATIONS.contains(&single.as_str()) {
                    self.record(Kind::Derivation, span, single.clone());
                }
            }
        }
        syn::visit::visit_expr_call(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        let name = node.method.to_string();
        if DERIVATIONS.contains(&name.as_str()) {
            self.record(Kind::Derivation, node.method.span(), format!(".{name}()"));
        }
        syn::visit::visit_expr_method_call(self, node);
    }

    fn visit_expr_struct(&mut self, node: &'ast ExprStruct) {
        if let Some(last) = node.path.segments.last() {
            let name = last.ident.to_string();
            if COLOR_TYPES.contains(&name.as_str()) {
                self.record(
                    Kind::StructLiteral,
                    last.ident.span(),
                    format!("{name} {{ .. }}"),
                );
            }
            if name.to_ascii_lowercase().contains("gradient") {
                self.record(Kind::Gradient, last.ident.span(), name);
            }
        }
        syn::visit::visit_expr_struct(self, node);
    }

    fn visit_macro(&mut self, node: &'ast Macro) {
        let name = node
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string())
            .unwrap_or_default();
        if name == "color" {
            self.record(
                Kind::Constructor,
                node.path.segments[0].ident.span(),
                "color!",
            );
        }
        // Macro bodies (format!, vec!, json!, ...) are token streams; scan
        // them for hex strings and colour calls by re-parsing as expressions.
        if let Ok(exprs) = node
            .parse_body_with(syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated)
        {
            for expr in exprs {
                self.visit_expr(&expr);
            }
        } else {
            self.scan_tokens(node.tokens.clone());
        }
    }

    fn visit_lit_str(&mut self, node: &'ast LitStr) {
        self.check_hex(&node.value(), node.span());
    }
}

fn rust_files(root: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Developer tools, not the app: UI contract and golden-image
            // checkers.
            if path.file_name().is_some_and(|name| name == "bin") {
                continue;
            }
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn scan() -> Vec<Finding> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for source in ["ultra-terminal-iced/src", "ultra-terminal-core/src"] {
        rust_files(&crates.join(source), &mut files);
    }
    files.sort();
    assert!(files.len() > 50, "source scan found too few files");
    let mut findings = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(crates)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(&path).unwrap();
        let file = syn::parse_file(&source)
            .unwrap_or_else(|error| panic!("cannot parse {relative}: {error}"));
        let mut scanner = Scanner {
            file: &relative,
            item: Vec::new(),
            findings: Vec::new(),
        };
        scanner.visit_file(&file);
        findings.extend(scanner.findings);
    }
    findings
}

#[test]
fn every_colour_site_comes_from_the_theme_or_is_reviewed() {
    let findings = scan();
    let mut counted: BTreeMap<(String, String, Kind), Vec<&Finding>> = BTreeMap::new();
    for finding in &findings {
        counted
            .entry((finding.file.clone(), finding.item.clone(), finding.kind))
            .or_default()
            .push(finding);
    }

    let mut problems = Vec::new();
    for finding in findings
        .iter()
        .filter(|finding| finding.kind == Kind::Gradient)
    {
        problems.push(format!(
            "{}:{} `{}` uses a gradient; the design system allows none in product UI",
            finding.file, finding.line, finding.what
        ));
    }
    for ((file, item, kind), sites) in &counted {
        if *kind == Kind::Gradient {
            continue;
        }
        let allowed = ALLOWED
            .iter()
            .find(|(f, i, k, _, _)| f == file && i == item && k == kind);
        match allowed {
            Some((_, _, _, count, _)) if *count == sites.len() => {}
            Some((_, _, _, count, _)) => problems.push(format!(
                "{file} `{item}`: {} {kind:?} site(s), {count} allowed — review the change:\n{}",
                sites.len(),
                describe(sites)
            )),
            None => problems.push(format!(
                "{file} `{item}` creates colours outside the theme ({kind:?}). Use a theme \
                 role via `palette::*`, or add a recipe to ultra-terminal-theme's ROLE_MAP:\n{}",
                describe(sites)
            )),
        }
    }
    for (file, item, kind, _, reason) in ALLOWED {
        assert!(!reason.is_empty());
        if !counted.contains_key(&((*file).into(), (*item).into(), *kind)) {
            problems.push(format!(
                "stale allowlist entry {file} `{item}` {kind:?}; remove it"
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n\n"));
}

fn describe(sites: &[&Finding]) -> String {
    sites
        .iter()
        .map(|site| format!("    {}:{}  {}", site.file, site.line, site.what))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The scanner itself must catch what it claims to catch.
#[test]
fn scanner_detects_each_kind_of_colour_site() {
    let source = r##"
        fn literal() -> Color { Color::from_rgb8(1, 2, 3) }
        fn constant() -> Color { Color::WHITE }
        fn literal_struct() -> Rgba { Rgba { r: 1, g: 2, b: 3, a: 4 } }
        fn tuple() -> Rgb { Rgb(1, 2, 3) }
        fn hex() -> &'static str { "#a1b2c3" }
        fn derived(a: Rgba, b: Rgba) -> Rgba { a.blend(b, 0.5) }
        fn faded(a: Color) -> Color { a.scale_alpha(0.5) }
        fn ramp() -> Gradient { Gradient::Linear(Default::default()) }
        fn native() { NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 1.0); }
        fn formatted() -> String { format!("{}#ffffff", 1) }
        fn nested() -> Value { json!({ "theme": { "background": "#123456" } }) }
        fn transparent() -> Color { Color::TRANSPARENT }
        #[cfg(test)]
        mod tests { fn ignored() -> Color { Color::BLACK } }
    "##;
    let file = syn::parse_file(source).unwrap();
    let mut scanner = Scanner {
        file: "fixture.rs",
        item: Vec::new(),
        findings: Vec::new(),
    };
    scanner.visit_file(&file);
    let found: Vec<(String, Kind)> = scanner
        .findings
        .iter()
        .map(|finding| (finding.item.clone(), finding.kind))
        .collect();
    for expected in [
        ("literal", Kind::Constructor),
        ("constant", Kind::Constructor),
        ("literal_struct", Kind::StructLiteral),
        ("tuple", Kind::Constructor),
        ("hex", Kind::HexString),
        ("derived", Kind::Derivation),
        ("faded", Kind::Derivation),
        ("ramp", Kind::Gradient),
        ("native", Kind::Constructor),
        ("formatted", Kind::HexString),
        ("nested", Kind::HexString),
    ] {
        assert!(
            found.contains(&(expected.0.to_owned(), expected.1)),
            "scanner missed {expected:?}; found {found:?}"
        );
    }
    assert!(!found.iter().any(|(item, _)| item == "transparent"));
    assert!(!found.iter().any(|(item, _)| item == "ignored"));
}
