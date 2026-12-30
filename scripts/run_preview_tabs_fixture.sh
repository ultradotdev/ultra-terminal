#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SOURCE_APP="$REPO_ROOT/dist/Ultra Terminal.app"
BUILD=1
STATE_ROOT=""
REAL_HOME="$(cd "${HOME:?HOME must be set}" && pwd -P)"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-build)
      BUILD=0
      shift
      ;;
    --root)
      STATE_ROOT="${2:?--root requires a path}"
      shift 2
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "The Preview fixture requires macOS WebKit." >&2
  exit 1
fi

if [[ "$BUILD" == "1" ]]; then
  CODESIGN_IDENTITY=- bash "$REPO_ROOT/scripts/build_macos_app.sh" --official --app-only
fi
if [[ ! -d "$SOURCE_APP" ]]; then
  echo "Missing packaged app: $SOURCE_APP" >&2
  exit 1
fi

if [[ -z "$STATE_ROOT" ]]; then
  STATE_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/ultra-preview-tabs.XXXXXX")"
fi
mkdir -p "$STATE_ROOT"
STATE_ROOT="$(cd "$STATE_ROOT" && pwd -P)"
case "$STATE_ROOT" in
  "$REAL_HOME"|"$REAL_HOME"/*)
    echo "Refusing to run a fixture inside the real home directory: $STATE_ROOT" >&2
    exit 1
    ;;
esac
FIXTURE_HOME="$STATE_ROOT/home"
FIXTURE_ZDOTDIR="$STATE_ROOT/zsh"
mkdir -p "$STATE_ROOT/config" "$STATE_ROOT/fixture" "$FIXTURE_HOME" "$FIXTURE_ZDOTDIR"

CANDIDATE_APP="$STATE_ROOT/Ultra Terminal Preview Tabs.app"
rm -rf "$CANDIDATE_APP"
ditto "$SOURCE_APP" "$CANDIDATE_APP"
SUFFIX="$(basename "$STATE_ROOT" | tr -cd '[:alnum:].-')"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleIdentifier dev.ultra.terminal.preview-tabs.$SUFFIX" \
  "$CANDIDATE_APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleDisplayName Ultra Terminal Preview Tabs" \
  "$CANDIDATE_APP/Contents/Info.plist"
codesign --force --deep --options runtime --sign - \
  --entitlements "$REPO_ROOT/assets/UltraTerminal.entitlements" \
  "$CANDIDATE_APP" >/dev/null

LOG_FILE="$STATE_ROOT/preview-tabs.log"
SERVER_LOG="$STATE_ROOT/preview-server.log"
DIAGNOSTIC_LOG="$STATE_ROOT/preview-native-diagnostics.jsonl"
BOOTSTRAP_CAPTURE="$STATE_ROOT/preview-tabs-bootstrap.png"
APP_PID=""
SERVER_PID=""

rm -f "$DIAGNOSTIC_LOG"

cleanup() {
  if [[ -n "$SERVER_PID" ]] && kill -0 "$SERVER_PID" 2>/dev/null; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

if [[ ! -x "$STATE_ROOT/fixture/.preview-server" ]]; then
  /usr/bin/env \
    "HOME=$FIXTURE_HOME" \
    "ZDOTDIR=$FIXTURE_ZDOTDIR" \
    "ULTRA_TERMINAL_CONFIG_HOME=$STATE_ROOT/config" \
    "ULTRA_ICED_WINDOW_WIDTH=1440" \
    "ULTRA_ICED_WINDOW_HEIGHT=900" \
    "ULTRA_ICED_CAPTURE_PATH=$BOOTSTRAP_CAPTURE" \
    "$CANDIDATE_APP/Contents/MacOS/Ultra Terminal" \
    --ui-test-fixture "$STATE_ROOT/fixture" \
    --ui-workbench-scenario release-0-4a-preview-tabs-and-web-surfaces \
    >"$LOG_FILE" 2>&1
fi
if [[ ! -x "$STATE_ROOT/fixture/.preview-server" ]]; then
  echo "The Preview server fixture was not generated. Log: $LOG_FILE" >&2
  exit 1
fi

"$STATE_ROOT/fixture/.preview-server" >"$SERVER_LOG" 2>&1 &
SERVER_PID=$!

open -n -F -a "$CANDIDATE_APP" \
  --stdout "$LOG_FILE" \
  --stderr "$LOG_FILE" \
  --env "HOME=$FIXTURE_HOME" \
  --env "ZDOTDIR=$FIXTURE_ZDOTDIR" \
  --env "ULTRA_TERMINAL_CONFIG_HOME=$STATE_ROOT/config" \
  --env "ULTRA_TERMINAL_PREVIEW_DIAGNOSTICS=$DIAGNOSTIC_LOG" \
  --env "ULTRA_ICED_WINDOW_WIDTH=1440" \
  --env "ULTRA_ICED_WINDOW_HEIGHT=900" \
  --args \
  --ui-test-fixture "$STATE_ROOT/fixture" \
  --ui-workbench-scenario release-0-4a-preview-tabs-and-web-surfaces

for _ in $(seq 1 100); do
  APP_PID="$(pgrep -f -- "--ui-test-fixture $STATE_ROOT/fixture" | tail -n 1 || true)"
  [[ -n "$APP_PID" ]] && break
  sleep 0.1
done
if [[ -z "$APP_PID" ]]; then
  echo "Ultra Terminal did not launch. Log: $LOG_FILE" >&2
  exit 1
fi

echo "Preview candidate running as PID $APP_PID"
echo "Persistent two-launch root: $STATE_ROOT"
echo "App log: $LOG_FILE"
echo "Native Preview diagnostics: $DIAGNOSTIC_LOG"
echo "Fixture server: http://127.0.0.1:46142"
echo "Close the app to stop the fixture server. Relaunch with:"
echo "  scripts/run_preview_tabs_fixture.sh --no-build --root '$STATE_ROOT'"

while kill -0 "$APP_PID" 2>/dev/null; do
  sleep 1
done
