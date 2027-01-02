# Changelog

All notable product changes are documented here.

## [0.6.0] - Unreleased

### Find and reuse terminal output

- Press **⌘F** in a terminal or live agent tab to search scrollback. Match case, use regular expressions and jump between results with **⌘G** and **⇧⌘G**.
- Select text and scroll. The selection now stays with the original lines until they leave the buffer.
- In local Zsh, jump between command outputs, copy a command or its output, and recall a single-line command for editing before you run it.
- See elapsed time and exit status. Remote shells that emit OSC 133 markers can report individual commands over SSH.

### Follow work in the background

- See running, completed and failed commands and terminal bells in tabs and projects.
- Opt in to macOS notifications for background commands that take at least ten seconds and for terminal bells. Alerts omit command text, output and paths.

### Bring your own shell

- Manage aliases and SSH hosts in **Preferences → Shell & Connections**. Review changes, connect in a new tab and restore encrypted local backups of files edited through the forms.
- Enable Mac navigation, undo, redo and multiline shortcuts in new Zsh tabs with Emacs bindings. Mouse selection stays available for copying.
- Optionally use Homebrew’s `zsh-autosuggestions` plugin without editing your startup files.

## [0.5.2] - 2026-12-31

- Check for signed updates from the Ultra Terminal menu, Command Palette or General preferences.
- Choose manual checks, daily notifications or background downloads that install on quit. An automatic update leaves active terminals running until you quit.

## [0.5.1] - 2026-12-31

- Move a live terminal tab into a new project without restarting the shell. Its current folder becomes the project root.
- Use **+** beside Projects to search your default directory or choose or create a folder elsewhere. Canceling the folder dialog keeps your search.
- Save newly opened projects immediately, even when Git discovery is slow.

- Build Terminal Workspace from source without private design tokens. Official releases retain Ultra branding and the three exclusive Ultra themes.
- Generate a Homebrew cask from the verified, notarized installer.
- Bundle theme credits, the limited Ultra Theme License and application notices.
- Verify notices in the signed application and mounted disk image. Add an isolated Tart smoke test for first launch and workspace restoration.

## [0.5.0] - Private candidate

### Security

- Update bundled SQLite, JSON parsing, URL handling, cookie and async runtime dependencies. Reject yanked packages in release checks.
- Remove the hardened runtime exceptions for unsigned executable memory and library validation, and drop the Apple Events automation entitlement.

### Added

- A drag-to-Applications installer with a Retina background and fixed Finder layout.

- Permanent Terminal workspace with restorable tabs and splits, a directory-following Inspector and a command to create a project from the active shell.
- A replayable 12-step tour under Help → Take the Tour.
- Paste confirmation and opt-in plaintext draft recovery.
- Preview tabs backed by native WebKit surfaces in the Inspector and general panes.
- Safe HTTP, HTTPS, localhost, and project-bounded local HTML, SVG, image, and PDF previews.
- Preview navigation commands, related popups, native downloads, shared login state, and confirmed website-data clearing.

- Syntax highlighting in the Ultra themes follows each palette's TextMate
  scope rules: operators, parameters, properties, constants, namespaces,
  macros, escapes, `self` and decorators get their own colours, and
  italic, bold, underline and strikethrough styles are drawn.
- Ultra Vivid and Ultra Broadcast built-in themes alongside Ultra Dusk, all
  three generated from the pinned `ultra-design-tokens` v1.0.0 release
  (`vendor/ultra-design-tokens` submodule).
- Colour provenance and design-system rule tests: every colour the app paints
  is a theme role or a reviewed content/animation exception, and the Ultra
  themes keep their role hues, area rule and published contrast targets.

### Changed

- Project root and Inspector folder changes happen quietly. Errors and save prompts still appear.

- Rounded panes with four-point gaps, consistent focus colors and theme-aware tooltips, toasts, selections and Markdown code blocks.
- Configuration schema 4 and workspace schema 7. Crash recovery is off by default.
- The active workspace now declares Apache-2.0. Previous MIT attribution is preserved in NOTICE.
- Ultra Dusk now matches the design-system export exactly; several
  hand-tuned values (pure-white selected labels, selection and hover surfaces)
  changed to their token values.
- Iced's fallback widget theme, focused pane grounds, IME preedit, command
  palette, section header and embedded-action states, and contrast repairs
  now come from the active theme instead of fixed black/white or runtime
  blends.
- Workspace persistence schema 7 restores Preview identity and last completed locations lazily.
- Preview tabs move between the Inspector and general panes without recreating their native surface.
- The editor highlights every language the language picker lists. It now
  shares two-face's grammars with code previews, so TOML, TypeScript, TSX,
  Dockerfile and the others no longer fall back to plain text. Languages
  resolve to their grammar by name (F# no longer gets GLSL), bare file names
  such as `Dockerfile` are detected, and hidden helper grammars are no
  longer offered as languages.

## [0.3.0] - 2026-08-19

### Added

- Native Iced workbench with project-scoped Inspectors, general panes, movable
  heterogeneous tabs, editor views, local Git workflows, and Agent sessions.
- End-to-end terminal compatibility for modern CLI and mouse-enabled TUI
  applications, including Kitty keyboard negotiation, focus and mouse reports,
  synchronized output, OSC 8 hyperlinks, extended SGR styles, Unicode
  occupancy, and application cursor control.
- Comprehensive command registry shared by the Command Palette, native macOS
  menus, controls, and customizable keybindings.
- Preferences for fonts, themes, terminal behavior, workspace behavior, command
  palette size, responsive utility behavior, and shortcut overrides.
- Native Zsh command-history continuity across newly opened terminal sessions.
- Lazy virtualized project Files tree and progressive Quick Open for large
  repositories without a fixed entry ceiling.
- Stable product identity, safe pre-stable state migration, canonical arm64 app
  packaging, and a locally signed candidate DMG.
- Empty general panes and zero-tab projects, with explicit New Terminal and
  Quick Open recovery actions and a final-tab movement preference.

### Changed

- The Iced application is now the repository’s default build, run, and test
  target.
- The retired egui package is archived under `legacy/egui` and excluded from
  production builds.
- Local Git is the complete in-app source-control boundary. Pull requests remain
  on GitHub.

### Fixed

- Existing stable schema-4 workspaces now pass product-state preflight and reach
  the normal schema-5 startup migrator instead of being misreported as corrupt.

### Security

- Migration is locked, staged, validated, atomic, idempotent, and source
  preserving.
- Quit and close operations share dirty-document and active-process safety
  checks.

### Release status

Gate E artifacts are ad-hoc signed for local review and explicitly report
`notarized: false`. Developer ID signing, entitlement minimization,
notarization, and stapling are deferred to Gate F.
