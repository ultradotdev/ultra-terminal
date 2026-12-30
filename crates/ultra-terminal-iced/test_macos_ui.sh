#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
APP_NAME="Ultra Terminal"
APP_DIR="${1:-$ROOT/dist/$APP_NAME.app}"
BIN="$APP_DIR/Contents/MacOS/$APP_NAME"

if [[ ! -x "$BIN" ]]; then
  echo "Missing packaged executable: $BIN" >&2
  echo "Build it with: CODESIGN_IDENTITY=- bash crates/ultra-terminal-iced/build_macos_app.sh --clean" >&2
  exit 1
fi

accessibility_enabled="$(osascript -e 'tell application "System Events" to get UI elements enabled' 2>/dev/null || true)"
if [[ "$accessibility_enabled" != "true" ]]; then
  cat >&2 <<'EOF'
Packaged Ultra Terminal interaction tests require temporary macOS Accessibility access.

Enable the terminal or Codex process running this script at:
  System Settings > Privacy & Security > Accessibility

Run this script again after enabling access. Screen Recording is not required.
Accessibility access can be disabled immediately after the smoke test.
EOF
  exit 2
fi

state_root="$(mktemp -d /private/tmp/ultra-iced-ui-smoke.XXXXXX)"
log_file="$state_root/app.log"
ULTRA_TERMINAL_CONFIG_HOME="$state_root/config" "$BIN" >"$log_file" 2>&1 &
app_pid=$!

cleanup() {
  kill "$app_pid" 2>/dev/null || true
}
trap cleanup EXIT

for _ in {1..40}; do
  if osascript -e "tell application \"System Events\" to exists process \"$APP_NAME\"" 2>/dev/null | grep -q true; then
    break
  fi
  sleep 0.25
done

if ! osascript -e "tell application \"System Events\" to exists process \"$APP_NAME\"" 2>/dev/null | grep -q true; then
  echo "The packaged app did not expose a window. Log: $log_file" >&2
  exit 1
fi

osascript <<EOF
tell application "System Events"
  tell process "$APP_NAME"
    set frontmost to true
    keystroke "printf 'a b c\\n'"
    key code 36
    delay 0.5
    keystroke "echo hello world"
    key code 36
  end tell
end tell
EOF

sleep 1
workspace="$state_root/config/workspace.json"
if [[ ! -f "$workspace" ]] || ! grep -q '"root": "/Users/' "$workspace"; then
  echo "Packaged startup did not persist a home-rooted workspace: $workspace" >&2
  exit 1
fi

echo "Packaged Ultra Terminal smoke test passed. Isolated state: $state_root"
