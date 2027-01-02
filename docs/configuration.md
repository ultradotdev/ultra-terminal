# Configuration Reference

Source builds use `~/Library/Application Support/org.Community.TerminalWorkspace`.
They skip preview migration. Official Ultra Terminal stores stable state under

```text
~/Library/Application Support/dev.Ultra.UltraTerminal
```

`config.json` contains user preferences, `workspace.json` contains project and
pane state, and `themes/` contains imported themes. Writes are atomic.

Set `ULTRA_TERMINAL_CONFIG_HOME` to use an exact alternate root. The older
`ULTRA_ICED_CONFIG_HOME` variable is accepted only as a compatibility alias,
and the stable variable wins when both are present. Overrides disable ambient
state migration.

## Configuration schema 4

Every user-configurable field is available in Preferences. Runtime-owned schema
and window state are persisted but are not presented as ordinary editable
settings.

| Field | Type | Default | Notes |
|---|---|---|---|
| `schema_version` | integer | `4` | Runtime-owned. |
| `shell` | string | `$SHELL`, then `/bin/zsh` | Must resolve to an available executable. Applies to new terminal tabs. |
| `theme` | string | `Catppuccin Mocha` (official builds use `Ultra Dusk`) | Built-in or installed custom theme name. |
| `font_family` | string | `Automatic` | Installed monospaced font or automatic selection. |
| `font_size` | number | `13.0` | Clamped to 9 through 24 points. |
| `scrollback` | integer | `10000` | Clamped to 1,000 through 200,000 lines. Also supplies default Zsh history sizes for new terminals when the user has not configured them. |
| `terminal_mouse_bypass_modifier` | enum | `Shift` | `Shift`, `Alt`, `Logo`, or `Disabled`. |
| `terminal_scroll_direction` | enum | `Natural` | `Natural` or `Inverted`. |
| `activity_notifications` | boolean | `false` | Allow macOS notifications for background bells and long command completions. |
| `prompt_editing` | boolean | `false` | Enable ZLE keyboard shortcuts in new local Zsh tabs with Emacs bindings. |
| `zsh_suggestions` | boolean | `false` | Load the installed Homebrew zsh-autosuggestions plugin in new Zsh tabs. |
| `confirm_paste` | boolean | `true` | Prompt before multiline pastes in a terminal or agent. |
| `plaintext_recovery_opt_in` | boolean | `false` | Save unencrypted drafts under `Recovery/` for crash recovery. |
| `collapse_empty_pane_after_tab_move` | boolean | `false` | Remove an emptied pane after moving its last tab. |
| `restore_workspace` | boolean | `true` | Recreate saved workspace structure on launch. |
| `default_directory` | path | user home | Starting folder for Terminal, Project Picker root and new-project fallback. |
| `project_rail_intent` | enum | `Pinned` | `Pinned` or `Unpinned`; responsive layout may still collapse it. |
| `project_rail_width_px` | number | `280` | Clamped to 240 through 360 pixels. |
| `project_rail_auto_hide_delay_ms` | integer | `500` | Clamped to 200 through 2,000 milliseconds. |
| `inspector_utility_auto_hide_delay_ms` | integer | `500` | Uses the same 200 through 2,000 millisecond range. |
| `inspector_utility_auto_hide_width_px` | number | `560` | Available-canvas threshold, clamped to 400 through 800 pixels. |
| `command_palette_visible_rows` | integer | `5` | Clamped to 3 through 10 entries. |
| `ui_density` | enum | `Standard` | `Compact`, `Standard`, or `Spacious`. |
| `wrap_long_lines` | boolean | `true` | Applies to editor views. |
| `new_project_inspector_open` | boolean | `false` | Initial Inspector state for projects opened later. |
| `shortcut_overrides` | object | `{}` | Keys are stable command IDs. See below. |
| `window` | object | platform defaults | Runtime-owned normal size, optional position, maximized state, and fullscreen state. |

Unknown or older fields are migrated through the supported schema path. Invalid
shells, dimensions, ranges, and shortcut entries are corrected without making
the file unreadable.

## Shortcut overrides

Each map key is a stable command ID. Omitting a key uses the registry default.
An explicit `null` binding unbinds the command.

```json
{
  "shortcut_overrides": {
    "files.quick-open": { "binding": null },
    "pane.split.right": {
      "binding": {
        "key": "d",
        "command": true,
        "control": false,
        "option": false,
        "shift": true
      }
    }
  }
}
```

Preferences is the supported editor for shortcuts because it validates
observable chords, detects conflicts, and warns before intercepting terminal
input.

## Themes

Both builds include ten third-party themes. Official builds add Ultra Dusk,
Ultra Vivid and Ultra Broadcast. These three palettes cannot be exported
as standalone JSON. `ThemeSpec` documents may set `background_focused` and the editor
roles `background_focused`, `gutter_background_focused`, `ime_preedit` and
`markup_*`; when absent they are derived from the theme's own colours.

Custom themes are normalized JSON `ThemeSpec` documents stored in `themes/`.
Use Import Theme and Export Current Theme from Preferences or the Command
Palette. Imports cannot use a built-in theme name. Replacement of an existing
custom theme requires confirmation.

## State that is not stored

Ultra Terminal does not write terminal contents, running processes,
credentials, Agent transcripts, command text, shell history, fixture state, or
diagnostic logs into `config.json` or `workspace.json`. Interactive Zsh history
continues to use the user’s native history file.

Workspace schema 7 identifies the permanent Terminal workspace with
`terminal_workspace`. Restoring a terminal starts a fresh process.

The workspace stores generic Preview identity, title, the last completed
sanitized HTTP or HTTPS location, or a validated local path and bounded read
root. It does not store WebKit history, URL user information, page contents,
cookies, browser tokens, permission decisions, or downloads. Persistent WebKit
website data remains in the app-owned macOS website data store and can be
cleared through the confirmed Preferences action.
