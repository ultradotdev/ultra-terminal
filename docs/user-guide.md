# Ultra Terminal User Guide

## First launch

The 12-step tour starts on a fresh setup. Replay it from **Help → Take the
Tour**, including after migration. Click the highlighted control to advance
without executing it. Use the arrow keys to go back or forward and Escape to
exit. The tour starts at the Command Palette, walks through projects and pane
tabs, then shows the Inspector, Files, Git, Agent Sessions and utility controls.

## From a shell to a project

**Terminal** stays at the top of the sidebar even when you close its last tab.
New shells start in the configured default directory, usually your home folder.
Split panes and open tabs as usual. With workspace restoration enabled, tabs
reopen with fresh shells. Running jobs do not resume.

The Inspector starts closed here. Open it with `Command-I` to follow the active
shell’s working directory. Starting Terminal does not recursively watch or
index your home folder.

After `cd`, open the Command Palette and choose **New project from terminal
CWD** to open the current working directory as a separate project. In a
regular project, the **…** menu also offers **Retarget to terminal CWD**.
Retarget changes the existing project root. Choose New project to keep both.

## Workbench

Each project owns its panes, tabs, Inspector state, and focused content. Use the
project rail to switch projects. The rail can stay pinned or auto-hide when the
window is narrow.

The Ultra Terminal icon in the top chrome opens the Command Palette. The
Project Picker searches immediate, non-hidden child folders of the configured
default directory. Press `Command-P` to open the picker.

- Click **+** beside **Projects** to search the default project directory. Use **Choose or Create Folder…** to create a folder there or browse elsewhere.
- To take a running terminal with you, open its pane’s **⌄** menu and choose **Move Tab to New Project**. The current folder becomes the project root. Other tabs and splits stay behind.
- To start a separate shell in that folder and leave the original tab in place, choose **New Project from Terminal CWD** in the Command Palette.

## Updates

If you’re on 0.5.1 or earlier, install the latest DMG manually once. In official builds with an update feed, choose **Ultra Terminal → Check for Updates…** or search the Command Palette for **Check for Updates**.

In **Preferences → General → Updates**, choose **Manual** to check only on request, **Notify** for daily checks, or **On quit** to download updates in the background and install them when you quit. Save your work before choosing to restart. A restored workspace opens new shells.

Source builds have no built-in updater.

## Commands and shortcuts

The Command Palette, native macOS menus, Preferences keybindings, and public UI
controls all use the same command registry. Open the palette with
`Command-Shift-P`. Disabled commands remain visible with an explanation.

Common defaults:

| Shortcut | Command |
|---|---|
| `Command-P` | Open Project |
| `Command-Shift-P` | Show Command Palette |
| `Command-,` | Open Preferences |
| `Command-T` | New Terminal |
| `Command-W` | Close Active Tab |
| `Command-O` | Quick Open |
| `Command-S` | Save Active File |
| `Command-I` | Toggle Inspector |
| `Command-F` | Find in the focused terminal, agent or editor |
| `Option-Command-F` | Find and Replace |
| `Command-Q` | Quit through safe confirmation |

Preferences can record, clear, or reset any bindable single-chord command.
Conflicting bindings are disabled instead of picking an arbitrary winner.
Bindings that may intercept terminal or TUI input require acknowledgement.

## Panes and tabs

Open the pane tab-strip menu to Split Right, Split Down, or Close Pane. New
splits start a shell in the active terminal directory when possible. Drag
dividers to resize. Drag tabs within or between visible pane strips to reorder
or move them. Moving the last tab keeps its empty source pane by default; the
Workspace preference can instead close the source pane after a successful move.

Closing the final tab leaves the pane open with actions for New Terminal and
Quick Open. A project may contain no terminal tabs. Empty panes remain valid
drop targets and can be closed when another general pane exists.

Close Pane can move its tabs to the nearest adjacent pane or close its contents
through the dirty-document and active-process safety flow. Ultra Terminal does
not close the sole general pane in a project.

## Find and reuse terminal output

Press **⌘F** in a shell or live agent tab to search the retained buffer.
**Aa** matches case and `.*` uses regular expressions. Use **⌘G** or
Return for the next result, **⇧⌘G** or Shift-Return for the previous one,
and Escape to close. The counter shows the current result and total, with a
plus sign at 50,000 results. Search runs on the buffer as you type.
Selections follow their rows as you scroll. Once the shell discards those
rows from scrollback they are no longer available to copy.

In a local Zsh tab, use the **Terminal** menu or **⌘⇧P** to copy the last
command, copy or select its output, or jump between previous and next
outputs. **Recall Last Command** inserts a single-line command at the prompt.
Check the line and press Return yourself. Output markers are kept in memory
for up to 128 commands with output. The status bar shows elapsed time and
exit status when the shell reports it.

Project and tab indicators show running (▶), finished (✓), failed (×)
and attention (!) states. The attention signal comes from a terminal bell.
An agent waiting silently for approval won't trigger it. Enable **Preferences
→ General → Activity notifications** for macOS alerts while the app is in
the background. Alerts cover bells and commands taking at least ten seconds.
They omit commands, paths and output.

### Command awareness over SSH

Ordinarily Ultra sees `ssh` as one long command. If the remote shell sends
[OSC 133 markers](https://learn.microsoft.com/en-us/windows/terminal/tutorials/shell-integration),
Ultra can track each remote command's output and status. Try `echo hello`
and then `false`. If the status bar changes to **Exit 1**, you're set.

Otherwise, paste **one** of the following blocks once at the remote prompt.
The hooks last until you leave that shell. They don't edit startup files
or install software. Your normal shell history settings still apply.

**Zsh**

```zsh
autoload -Uz add-zsh-hook
_ut_start() { printf '\033]133;C\007'; }
_ut_done() { local rc=$?; printf '\033]133;D;%d\007\033]133;A\007' "$rc"; }
add-zsh-hook preexec _ut_start
add-zsh-hook precmd _ut_done
PROMPT+=$'%{\e]133;B\a%}'
```

**Bash 4.4 or newer** with the default prompt expansion settings

```bash
PS1='\[\e]133;D;$?\a\e]133;A\a\]'"$PS1"'\[\e]133;B\a\]'
PS0=$'\e]133;C\a'"${PS0-}"
```

These examples use the current prompt. Prompt themes that replace it on
every redraw may need their own shell integration. A multiplexer can also
filter the markers. Try a direct SSH session first.

Ultra uses the visible text between the end of the prompt and the start
of output for **Copy Last Command** when it can identify a single line.
**Recall Last Command** stays disabled for text inferred from terminal
output. The SSH connection still counts as active for close confirmation.

### Enhanced prompt editing

Enable **Preferences → Terminal → Enhanced prompt editing** and open a
new local Zsh tab. The setting defaults to off. Ultra adds temporary
widgets to Zsh’s Emacs keymap. ZLE still handles history, completion,
undo and command execution. Your dotfiles remain unchanged.

| Gesture | Action |
| --- | --- |
| ⌘← / ⌘→ | Beginning or end of the line |
| ⌥← / ⌥→ | Backward or forward by a Zsh word |
| ⌘Z / ⇧⌘Z | Undo or redo |
| ⇧Return | Insert a newline without running the command |

Dragging selects terminal text for copying. It leaves the shell cursor in
place. Typing, deleting and pasting still edit at that cursor.
Keyboard shortcuts apply at the local prompt. SSH, running applications
and vi keymaps keep their own input handling.

### Optional inline suggestions

If your Zsh setup already provides suggestions, keep using it. Otherwise run
`brew install zsh-autosuggestions`, enable **Preferences → Terminal → Zsh
suggestions** and open a new Zsh tab. Start typing a previous command and
press Right Arrow to accept the suggestion with the plugin's default bindings.
Ultra Terminal leaves your shell startup files and Tab completion alone.

## Shell & Connections

Open **Preferences → Shell & Connections** and choose a startup file
or **SSH**. The utility reads the current user's `.zshrc`, `.zprofile`,
`.bashrc`, `.bash_profile` and `.ssh/config`. Zsh files respect an absolute
`ZDOTDIR` inherited by the app. No scripts are sourced during discovery.

- **Add alias** writes a single literal shell alias. Command values stay
  hidden in the list. Functions, exports and definitions in complex shell
  contexts are listed by name where recognized. Use **Open source** for
  definitions without an Edit button.
- **Add host** writes a standard OpenSSH block. **Connect** launches
  `/usr/bin/ssh` in a new tab. It uses your regular SSH settings, including
  any configured proxy or local commands. No remote hooks are installed.
  Only the main user config is listed. Use the source editor for includes,
  patterns, Match rules, repeated directives and advanced options.
- **Review changes** shows what the form will change. Save applies the
  edit without reloading a live shell. If the file changed externally,
  reload it and review your edits again.

### Backups and recovery

Each form save or restore first encrypts and verifies the previous state.
For direct edits in the regular editor, choose **Backups → Back up now**
before opening the source. Select a version under **Backups**, review the
summary and choose **Restore** to replace the entire file. Restoring a
version from before file creation removes the file after backing it up.

Ultra keeps up to ten snapshots per file under `shell-backups` in the
app configuration directory. The encryption key lives in the macOS login
Keychain. Losing the key makes the snapshots unreadable. A failed backup
blocks the replacement. The utility only manages regular UTF-8 files up
to 1 MiB with supported ownership and permissions. Symlinks and hard links
are left alone.

## Terminal and Zsh history

Terminal tabs run real PTYs. TUI applications receive keyboard, focus, paste,
mouse, drag, wheel, and cursor control according to the negotiated terminal
protocols. Hold the configured mouse-bypass modifier, Shift by default, to use
local terminal selection while an application has enabled mouse reporting.

By default, Ultra Terminal asks before pasting multiple lines or tabs into a
terminal or agent. Change **Preferences → General → Confirm multiline paste**
to skip these prompts. Other control characters still require confirmation.
The paste is cancelled if the original session loses focus.

For interactive Zsh shells, Ultra Terminal preserves explicit history
configuration. If no history file is configured, new terminals use
`~/.zsh_history`. When no incremental mode is selected, Ultra Terminal enables
Zsh’s native incremental append so a subsequently opened tab can recover prior
commands with Up-arrow or `Control-R`. Existing live tabs do not continuously
import one another’s history.

## Files and editor

The Files Inspector exposes a lazy, virtualized tree. Ignored and generated
paths remain browsable, and `.git` is visible but its repository root metadata
cannot be renamed or deleted from the UI. Quick Open discovers large projects
progressively without imposing a fixed entry ceiling.

Files open in the currently focused general pane. The editor supports search,
replace, Markdown source and preview, wrapped lines, native word and line
selection, drag selection outside the canvas, and conflict-safe save prompts.
File creation, folder creation, rename, and deletion act on the exact selected
Inspector path.

### Saving and recovering files

Editors accept UTF-8 text. Convert a copy first if a file uses another
encoding. Saving replaces a regular file atomically. Read-only files and
files with multiple hard links cannot be replaced this way.

When another tool changes your file, choose **Compare** to see the disk
version as removals and your version as additions. **Keep Local** dismisses
the warning for that version. Saving still asks before an overwrite.
**Reload Disk** replaces the edits in all views of that document.

**Preferences → General → Recover unsaved edits** is off by default. If enabled,
the app saves changed drafts every two seconds as private, unencrypted files in
its local Recovery folder. Saving or discarding the last copy clears the
current draft. After an unexpected exit, choose **Show in Finder**. Each
draft folder contains `original-path.txt` and `contents.txt`. Review the text
before copying it back. Delete recovered folders when you no longer need
them. The latest edits may be missing if the app stopped between checkpoints.

Markdown preview opens HTTP and HTTPS links in your browser. Links with
embedded credentials, local file URLs, and other schemes are blocked.

## Local Git

The Git Inspector shows working-tree changes and diffs while the pinned or
overlay utility provides repository actions. Supported workflows include:

- Initialize a plain folder without creating a nested repository beneath an
  existing parent repository.
- Stage, unstage, discard, delete untracked files, and commit.
- Create, switch, merge, and safely delete branches.
- Create and remove eligible worktrees.
- Fetch, fast-forward-only pull, push, select an upstream, cancel long-running
  operations, and recover conflicts.

Ultra Terminal does not implement hosted pull requests. Use GitHub for PR
creation, review, and merge strategy controls.

## Preview tabs

Use New Preview from a pane menu or the Preview menu to open a native web
surface in that pane. Open Preview in Inspector and Files → Open in Preview
target the Inspector. Preview tabs can be dragged between the Inspector and
general panes without losing their identity or current WebKit surface.

The Preview toolbar provides Back, Forward, Reload or Stop, an editable
location, and Open External. Defaults are `Command-L`, `Command-[`,
`Command-]`, and `Command-R`. Related web popups open as related Preview tabs
with the same app-owned login state. Downloads always ask for a destination.

HTTP, HTTPS, and localhost are supported. Local HTML, SVG, common images, and
PDF files must remain inside the canonical project root or an explicitly
selected custom Inspector root. JavaScript URLs, data URLs, embedded URL
credentials, and symlink escapes are rejected. Camera and microphone requests
remain subject to WebKit’s native origin prompt and macOS permission controls.
Use Preferences → General → Clear Website Data to clear cookies and caches
after confirmation.

## Agent sessions

Use a provider-specific New Agent command or the pane menu to start Claude
Code, Codex CLI, Gemini CLI, Google Antigravity, or OpenCode. Ultra Terminal
discovers installed providers through the effective login-shell environment,
not only the environment inherited from Finder.

The Agent Sessions Inspector lists provider sessions by creation order. A
double-click focuses the live tab or resumes a resumable session. Provider
catalog refreshes are isolated, adaptive, and preserve the last successful
rows during transient discovery failures.

## Preferences

Preferences provides General, Appearance, Terminal, Workspace, and Keybindings
pages. Numeric fields save after a short idle delay or when Preferences closes.
Theme imports are validated, custom themes cannot shadow built-ins, and failed
font loads keep the prior font and metrics.

See [configuration.md](configuration.md) for the exact persisted fields.

## Safe quit and restoration

Closing a tab, pane, project, window, or the application uses the same safety
lifecycle. Modified documents, running Agent processes, and active foreground
shell processes require a decision. An idle shell does not block quit.

Closing a terminal ends its shell and jobs still attached to its session,
including background jobs. On quit, Ultra Terminal also stops its agent helpers
and active Git network commands. To keep work running across quits, use a
separate session such as a detached tmux server.

Workspace restoration recreates projects, pane topology, tab identity, editor
views, Preview identities and last completed locations, Agent identities,
Inspector state, and shell working directories. Preview surfaces are created
only when visible and do not restore in-memory back-forward history. It does
not restore a process or terminal scrollback buffer.
