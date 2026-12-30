# Development Guide

## Workspace layout

The repository root is the active Cargo workspace:

- `crates/ultra-terminal-iced`: application shell, controllers, Iced views,
  fixtures, macOS menu bridge, persistence, Files, Git, Agents, and terminal
  projection.
- `crates/ultra-terminal-core`: PTY ownership, parser state, protocol encoding,
  shell bootstrap, and terminal snapshots.
- `crates/ultra-terminal-theme`: theme models and built-in palettes. The Ultra
  themes are built from `vendor/ultra-design-tokens` (see below).
- `vendor/ultra-design-tokens`: git submodule pinned to a release of the Ultra
  design tokens, the source of truth for Ultra Dusk, Vivid and Broadcast.
- `vendor/vt100`: pinned parser source with the maintained terminal extensions.
- `legacy/egui` (private archive only) is excluded from workspace builds.

The application follows controller-owned state and typed routes. Views render
immutable projections and emit exact scopes. Terminal parsing, query responses,
keyboard and mouse encoding, and PTY ownership remain outside Iced view code.
Generation-based terminal snapshots and scenes avoid rebuilding unchanged
content.

## Everyday commands

```bash
cargo build --locked
cargo run --locked
cargo test --workspace --locked -- --test-threads=1
scripts/check_iced_ui_contracts.sh
scripts/check_terminal_performance.sh
scripts/check_idle_resources.py
scripts/check_cargo_warnings.py
scripts/check_release_package.sh --source-only
```

`cargo build`, `cargo run`, and `cargo test` select the Iced default member.
Use package filters only when narrowing a diagnostic run, and
`cargo test --workspace` to include the theme and terminal-core suites.
`scripts/check_iced_ui_contracts.sh` runs the app and theme suites.

## Ultra themes and colour provenance

The default build uses Catppuccin Mocha and sets `TERM_PROGRAM=TerminalWorkspace`.
Official builds keep `TERM_PROGRAM=UltraTerminal`. Only authorized maintainers in the
private checkout need the following commands.

```bash
git submodule update --init vendor/ultra-design-tokens
cargo run --locked --features ultra-themes
scripts/check_iced_ui_contracts.sh --official
```

Ultra Dusk (the official default), Ultra Vivid and Ultra Broadcast are generated, not
authored, in this repository. `crates/ultra-terminal-theme/src/ultra.rs`
embeds `vendor/ultra-design-tokens/themes/<palette>.json` and fills every app
colour role through `ROLE_MAP`: each role is a token, a TextMate rule colour,
or a small documented derivation (a ≤10% state-layer mix, the scrim at another
alpha, or another tier of the same accent hue).

To take a new token release:

```bash
git -C vendor/ultra-design-tokens fetch --tags
git -C vendor/ultra-design-tokens checkout vX.Y.Z
```

then set `ULTRA_DESIGN_TOKENS_VERSION` in `ultra.rs` to match and run
`cargo test --workspace --features ultra-themes`. The tests fail if the two disagree.

The colour tests are the contract for "every colour comes from the theme":

- `crates/ultra-terminal-theme/tests/ultra_themes.rs`: pinning, recipe
  coverage and provenance, role hues, the area rule (full accents only on
  small elements; tints on surfaces), and the contrast targets each palette
  publishes in `CONTRAST.md`. Values the design system itself ships below
  target are listed in `KNOWN_UPSTREAM_SHORTFALLS` and must keep failing
  until fixed upstream.
- `crates/ultra-terminal-iced/tests/color_provenance.rs`: parses the app and
  terminal-core sources and fails on any colour literal, constructor, hex
  string, blend/alpha derivation or gradient that is not on its reviewed
  allowlist (theme-role conversions, terminal and web *content*, and toggle
  animation frames).
- `palette::tests::style_provenance_*` and
  `code_surface::tests::editor_style_paints_only_theme_colors`: render every
  style in every state under each Ultra theme and require each colour to be
  one of that theme's resolved colours.

Syntax highlighting follows each Ultra palette's TextMate `tokenColors`
rules, not a fixed set of categories. The editor canvas and code previews
both resolve a token through `syntax::syntax_palette`: its scope stack is
matched against the theme's rules with TextMate selector scoring (deepest
scope, then most specific selector, later rules winning ties), and the rule
supplies the colour and bold/italic/underline/strikethrough. Themes without
rules (One Dark, Solarized and the other third-party themes) keep the
semantic categories. The rules are the contract here too:

- `ultra_themes.rs` (`ultra_themes_carry_their_scope_rules`,
  `syntax_rules_cover_every_syntax_token`): every Ultra theme carries its
  rules, every rule colour is a palette token, every `syntax.*` token is used
  by a rule, and every `syntax.*-style` token is honoured. Places where the
  export disagrees with itself are listed in `KNOWN_SYNTAX_RULE_DISAGREEMENTS`
  and must keep failing until reconciled upstream.
- `syntax::tests`: every selector of every rule resolves to that rule;
  real Rust highlighting picks the expected rule per token (operators,
  parameters, constants, escapes, `self`, …); and samples in six languages
  paint only rule colours or the plain foreground.

Every surface uses one grammar set: `iced_code_editor::shared_syntax_set`
(two-face's extended grammars plus the bundled Ultra Markdown grammar, via
the vendored editor's `two-face` feature). The language registry hands the
editor each language's exact grammar name, and `iced_code_editor::find_syntax`
resolves a name or an extension. `language::tests` require every language the
picker offers to reach its own grammar, not plain text, and check common
files (`Cargo.toml`, `.ts`, `.tsx`, `Dockerfile`, `.yaml`, `.fs`, `.csv`).

New UI colour needs a theme role: add the field to the theme model and a
recipe to `ROLE_MAP`, then read it through `palette::*`.

## Deterministic UI fixtures

Production-backed scenarios are selected with `--ui-workbench-scenario` and
prepared under an isolated fixture root. Capture scripts copy and re-sign the
stable app with unique test bundle identifiers so LaunchServices does not
reuse another instance.

The release fixture is `stable-release-productization`. It prepares preview-only,
stable-wins, legacy-only, conflicting, corrupt, and interrupted migration
homes. The capture helper supports:

```bash
crates/ultra-terminal-iced/capture_stable_release_productization.sh migrated
crates/ultra-terminal-iced/capture_stable_release_productization.sh failure
```

Do not point fixtures at real user configuration or shell history.

`scripts/run_signed_app_liveness_smoke.sh` copies and re-signs the packaged app
with a unique test bundle identifier, starts the production-backed migrated
fixture, and records bounded process-health samples. It does not record terminal
contents, credentials, or user paths and does not depend on Accessibility UI
automation.

## Product metadata and packaging

The workspace package version and `[package.metadata.ultra-terminal]` in
`crates/ultra-terminal-iced/Cargo.toml` are the product authority. `build.rs`
exports the stable metadata to Rust. `scripts/read_product_metadata.py` gives
the same values to packaging and contract scripts through `cargo metadata`.

Only `scripts/build_macos_app.sh` implements application packaging. The
crate-local script delegates to it. The packager explicitly targets
`aarch64-apple-darwin` with `MACOSX_DEPLOYMENT_TARGET=13.0`.

## UI and warning contracts

`scripts/check_iced_ui_contracts.sh` runs the shared UI contract binary and the
Iced tests. `scripts/check_ui_contracts.sh` is a compatibility entry point that
delegates to the active Iced checks.

`scripts/check_cargo_warnings.py` compares compiler warnings to a categorized,
tracked baseline. New, removed, changed, or unclassified warnings require an
intentional review. Do not use crate-wide warning suppression.

## Idle resource check

`scripts/check_idle_resources.py` launches the release binary against isolated
configuration and measures what the app costs while nobody is using it:
average CPU (from cumulative CPU time), peak CPU, memory growth, and threads.
It runs three reproducible scenarios: this repository, a large folder that is
not a repository, and the same folder with a background writer producing
constant churn and bursts. `--include-home` adds the real home folder as an
informational scenario. Each window is sent to the background after launch,
since that is how a terminal idles; `--keep-focus` instead measures a focused,
untouched window, which also pays for cursor blinking. Build with `cargo build --release` first; the app opens
windows while the check runs.

The thresholds (2% average CPU when idle, 5% under churn, 50 MB growth) guard
the indexing design; before it, churn cost over 100% CPU and a home-folder
project grew by hundreds of megabytes a minute:

- The file tree lists folders lazily. Search catalogs load only when Quick Open
  or the file filter needs them: `git ls-files` for repositories, a walk capped
  by entry count and time otherwise.
- Watching uses folder-level FSEvents with OS-side coalescing, filters ignored
  and churn-heavy folders on the watcher thread, and is active only for the
  current project. A change marks the catalog stale and reloads only folders
  that are loaded; nothing re-walks a whole tree.
- Blocking filesystem and Git work runs on the blocking pool, never on the
  async workers.

## Packaged latency check

Run from the repository root on Apple Silicon. The review build goes into
`dist/review` and leaves the installed app alone.

```sh
CARGO_PROFILE_RELEASE_STRIP=none bash scripts/build_macos_app.sh --review
python3 scripts/measure_packaged_latency.py --samples 1200 --out /tmp/ultra-readback.json
python3 scripts/measure_packaged_latency.py --samples 1200 --echo-only --out /tmp/ultra-echo.json
```

Each run opens an isolated fixture for about six minutes. Leave its focus
and tabs unchanged. The harness changes a file every second and the PTY
prints 400 extra lines every fifth input. The JSON separates those bursts
from ordinary input and reports the median, p95, p99 and maximum in ms.

Echo timing starts at the app's keyboard handler and ends when the terminal
snapshot contains the reply. Readback timing starts at the same point and
ends at the screenshot callback. It includes GPU capture overhead and skips
hardware input, OS dispatch and display scanout. Compare the process samples
with the echo-only run to investigate measurement overhead.

## Contribution rules

- Start substantial UI changes with the HTML interaction mockup and
  production-backed fixture defined by the delivery contract.
- Keep public commands in the shared registry. Do not create feature-local
  palette or native-menu catalogs.
- Preserve exact project, pane, tab, editor, Agent, and repository scopes.
- Keep terminal protocol state and filesystem or process execution out of
  views.
- Use small rollback-safe commits and do not mix unrelated formatting churn.
- Never commit credentials, Agent transcripts, shell history, or real user
  state.
