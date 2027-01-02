![Ultra Terminal icon](assets/ultra-terminal.iconset/icon_128x128.png)

# Ultra Terminal

**A Mac terminal that remembers how you work on each project.**

Apple Silicon · macOS 13+ · 0.6.0

[Download for Mac](https://github.com/ultradotdev/ultra-terminal/releases/latest) · [Build from source](#source-build) · [User guide](docs/user-guide.md) · [What’s new](CHANGELOG.md)

You open a terminal to run one command. Twenty minutes later you’ve got a dev
server running, an agent editing three files, and a browser pointed at localhost.
Then somebody asks you to check something in another repo.

**Switch projects. Leave everything where it is.** When you come back, the
server is still running, the agent has its own tab, and the diff is right
beside the code.

Ultra Terminal is a native macOS app built in Rust. Each project gets its own
shells, split panes, editor, web previews and Inspector. For the days when you
really do just need one command, there’s always a plain terminal at the top
of the sidebar.

## Install

[Download the latest DMG](https://github.com/ultradotdev/ultra-terminal/releases/latest)
and drag Ultra Terminal into Applications. Or install it with Homebrew.

```sh
brew install --cask ultradotdev/tap/ultra-terminal
```

Already running 0.5.2 or later? Choose **Ultra Terminal → Check for Updates…**.
To download updates in the background and install them when you quit, choose
**Preferences → General → Updates → On quit**.

## Start with a shell. Keep the good setups.

Open **Terminal**, `cd` into a repo and get to work. Split the pane to run
tests beside your editor. Drag a busy shell into another pane without
restarting it.

Decided this needs a project? Open the **⌄** menu beside your tabs and choose
**Move Tab to New Project**. Your shell keeps running, and its current folder
becomes the project root. Starting fresh? Click **+** beside **Projects** to
open the project picker. Use **Choose or Create Folder…** to browse elsewhere.

Even after you quit, Ultra Terminal remembers the layout, open files and
working directories. Shells start fresh on relaunch. Use `tmux` for jobs you
want to keep running across quits.

## Find the failure without running the build again

You switched projects while the tests ran. A failed tab tells you where to
look. Press **⌘F** to search the output, or choose **Copy Last Output** in
a local Zsh tab to grab the result without the command or the next prompt.
Scroll back to check the context and your selection stays with the text.

If you’d rather leave the window behind, turn on **Activity notifications**.
Get a heads-up for long commands and terminal bells without putting the
command, its output or your working directory on the notification.

## See what your agent actually changed

Run **Claude Code**, **Codex CLI**, **Gemini CLI**, **Google Antigravity** or
**OpenCode** with your existing CLI setup. Open the Inspector with **⌘I**
and keep it beside the conversation.

- **Files** — Jump to the file with **⌘O**, make an edit, or preview a Markdown document.
- **Git** — Read the diff while the agent works. Stage the files you want, commit and push. Branches and worktrees are here too.
- **Agent Sessions** — Double-click a session to jump to its live tab or resume it when the provider supports it.

Press **⌘I** again when you want the full window back.

## Put localhost next to the logs

Choose **New Preview** from the pane menu and enter your local server’s URL.
Keep the page beside its server output, or drag it into the Inspector to give
your code more room. The same WebKit page stays live as you move it.

You can also open a local HTML file, inspect an SVG, or check a generated PDF
without leaving the project.

## Keep your shell setup portable

Open **Preferences → Shell & Connections** to add an alias, edit an SSH
host or connect in a new tab. Changes go into your regular shell and SSH
files, so they work in other terminals too. Review the changes before saving.
Ultra backs up the file locally and encrypts it with a key in your Mac’s
Keychain before applying a form edit.

## Make it yours

Bring your Zsh history, Powerline prompt and favorite terminal apps. Ultra
Terminal supports true color, Unicode, mouse reporting and synchronized
output. In official builds, pick **Ultra Dusk**, **Ultra Vivid** or **Ultra Broadcast**, or import
a theme. Press **⌘,** to tune fonts, shortcuts and workspace behavior.

On first launch, a short tour walks you through the window from left to
right. Replay it anytime from **Help → Take the Tour**.

## Source build

You’ll need an Apple Silicon Mac running
macOS 13 or later, Xcode Command Line Tools, Git, a current Rust toolchain
with the `aarch64-apple-darwin` target. Agent CLIs are optional.

The source build runs as **Terminal Workspace** with ten bundled themes
and Catppuccin Mocha selected. No private repository or signing key is needed.

```bash
cargo run --locked
```

### Local app bundle and settings

Run `scripts/build_macos_app.sh --review` to create the ad hoc signed
`dist/source/Terminal Workspace.app`. It uses its own settings directory
and skips migration of official workspaces. See [Branding](BRANDING.md)
before distributing a fork and [Releasing](RELEASING.md) for official builds.

Official Ultra Terminal state lives at

```text
~/Library/Application Support/dev.Ultra.UltraTerminal
```

The directory contains `config.json`, `workspace.json`, installed themes, and
product-state migration records. On first stable launch, valid state from the
pre-stable Iced application is imported automatically only when valid stable
state does not already exist. Source data is preserved.

For isolated development or testing, set:

```bash
ULTRA_TERMINAL_CONFIG_HOME="$(mktemp -d)" cargo run --locked
```

`ULTRA_ICED_CONFIG_HOME` remains a compatibility alias. The stable variable
takes precedence. An override disables ambient migration discovery.

### Before you use it for daily work

Local review builds are not notarized and updates are manual. Unsaved edit
recovery is off by default. Enabling it writes plaintext drafts to disk.
See the [security policy](SECURITY.md) for details.

## Explore further

[Configuration and shortcuts](docs/configuration.md) ·
[Development guide](docs/development.md) ·
[Contributing](CONTRIBUTING.md) ·
[Release checklist](RELEASING.md)

## License

The active first-party workspace uses the [Apache License 2.0](LICENSE).
[NOTICE](NOTICE) preserves earlier attribution. Archived experiments,
vendored code and the separate design-token repository retain their own terms.
Keith Posehn retains ownership of the Ultra Design System. See the
[Ultra Theme License](docs/Ultra-Theme-License.md) and
[third-party notices](THIRD_PARTY_NOTICES.md).
