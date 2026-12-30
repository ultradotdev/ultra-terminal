#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SOURCE_APP="$ROOT/dist/Ultra Terminal.app"
SOURCE_BIN="$SOURCE_APP/Contents/MacOS/Ultra Terminal"
TMP_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/ultra-ui-test.XXXXXX")"
APP="$TMP_ROOT/Ultra Terminal UI Test.app"
BIN="$APP/Contents/MacOS/Ultra Terminal"
CONFIG_HOME="$TMP_ROOT/config"
FIXTURE_ROOT="$TMP_ROOT/fixture"
LOG_FILE="$TMP_ROOT/ultra-terminal.log"
APP_PID=""

cleanup() {
  local status=$?
  if [[ -n "$APP_PID" ]] && kill -0 "$APP_PID" 2>/dev/null; then
    kill "$APP_PID" 2>/dev/null || true
    wait "$APP_PID" 2>/dev/null || true
  fi
  if [[ "$status" -ne 0 && -s "$LOG_FILE" ]]; then
    echo "--- packaged app log ---" >&2
    sed -n '1,200p' "$LOG_FILE" >&2
  fi
  rm -rf "$TMP_ROOT"
  return "$status"
}
trap cleanup EXIT

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Packaged UI smoke tests require macOS." >&2
  exit 1
fi

accessibility_enabled="$(osascript -e 'tell application "System Events" to get UI elements enabled' 2>/dev/null || true)"
if [[ "$accessibility_enabled" != "true" ]]; then
  cat >&2 <<'EOF'
Accessibility permission is required for the packaged-app smoke test.
Open System Settings > Privacy & Security > Accessibility, enable Codex (or the
terminal process running this script), then rerun scripts/test_macos_ui.sh.
This permission can be disabled immediately after the test finishes.
EOF
  exit 2
fi

mkdir -p "$CONFIG_HOME" "$FIXTURE_ROOT/plain-project/src" "$FIXTURE_ROOT/repo-project/src"
printf 'plain fixture\n' > "$FIXTURE_ROOT/plain-project/README.md"
printf 'fn main() {}\n' > "$FIXTURE_ROOT/plain-project/src/main.rs"
printf 'repo fixture\n' > "$FIXTURE_ROOT/repo-project/README.md"
printf 'pub fn fixture() {}\n' > "$FIXTURE_ROOT/repo-project/src/lib.rs"

git -C "$FIXTURE_ROOT/repo-project" init -q
git -C "$FIXTURE_ROOT/repo-project" config user.email "ui-test@ultra.invalid"
git -C "$FIXTURE_ROOT/repo-project" config user.name "Ultra UI Test"
git -C "$FIXTURE_ROOT/repo-project" add README.md src/lib.rs
git -C "$FIXTURE_ROOT/repo-project" commit -qm "fixture baseline"
printf 'dirty repo fixture\n' >> "$FIXTURE_ROOT/repo-project/README.md"
printf 'untracked\n' > "$FIXTURE_ROOT/repo-project/scratch.txt"

if [[ "${1:-}" != "--no-build" ]]; then
  CODESIGN_IDENTITY=- bash "$ROOT/scripts/build_macos_app.sh" --official --clean --app-only
fi
if [[ ! -x "$SOURCE_BIN" ]]; then
  echo "Missing packaged app executable: $SOURCE_BIN" >&2
  exit 1
fi

# A test-only bundle identity prevents LaunchServices from routing activation
# and Accessibility to another running Ultra Terminal instance.
ditto "$SOURCE_APP" "$APP"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleIdentifier dev.ultra.terminal.test.ui-smoke.p$$" \
  "$APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleDisplayName Ultra Terminal UI Test" \
  "$APP/Contents/Info.plist"
codesign --force --deep --options runtime --sign - \
  --entitlements "$ROOT/assets/UltraTerminal.entitlements" \
  "$APP" >/dev/null

open -n -F -a "$APP" \
  --stdout "$LOG_FILE" \
  --stderr "$LOG_FILE" \
  --env "ULTRA_TERMINAL_CONFIG_HOME=$CONFIG_HOME" \
  --args --ui-test-fixture "$FIXTURE_ROOT"

for _ in $(seq 1 100); do
  APP_PID="$(pgrep -f -- "--ui-test-fixture $FIXTURE_ROOT" | tail -n 1 || true)"
  [[ -n "$APP_PID" ]] && break
  sleep 0.1
done
if [[ -z "$APP_PID" ]]; then
  echo "LaunchServices did not start the packaged UI fixture." >&2
  exit 1
fi
echo "Launched packaged UI fixture as PID $APP_PID."

WINDOW_READY=0
for _ in $(seq 1 100); do
  if osascript -e "tell application \"System Events\" to tell (first process whose unix id is $APP_PID) to exists window 1" \
      2>/dev/null | grep -q true; then
    WINDOW_READY=1
    break
  fi
  sleep 0.1
done
if [[ "$WINDOW_READY" != "1" ]]; then
  cat >&2 <<'EOF'
The packaged fixture launched but its Accessibility window was not visible.
Run this script from Codex or Terminal with that application enabled under
System Settings > Privacy & Security > Accessibility.
EOF
  exit 2
fi

CLANG_MODULE_CACHE_PATH="$TMP_ROOT/swift-module-cache" \
SWIFT_MODULECACHE_PATH="$TMP_ROOT/swift-module-cache" \
xcrun swift "$ROOT/scripts/test_macos_ui.swift" \
  "$APP_PID" \
  "$FIXTURE_ROOT/plain-project/README.md" \
  "${ULTRA_UI_TAB_CYCLES:-25}"

echo "Packaged UI smoke test passed. Log: $LOG_FILE"
