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
  echo "The Ultra Dusk fixture requires macOS." >&2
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
  STATE_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/ultra-dusk-theme.XXXXXX")"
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

CANDIDATE_APP="$STATE_ROOT/Ultra Terminal Ultra Dusk.app"
rm -rf "$CANDIDATE_APP"
ditto "$SOURCE_APP" "$CANDIDATE_APP"
SUFFIX="$(basename "$STATE_ROOT" | tr -cd '[:alnum:].-')"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleIdentifier dev.ultra.terminal.ultra-dusk.$SUFFIX" \
  "$CANDIDATE_APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleDisplayName Ultra Terminal Ultra Dusk" \
  "$CANDIDATE_APP/Contents/Info.plist"
codesign --force --deep --options runtime --sign - \
  --entitlements "$REPO_ROOT/assets/UltraTerminal.entitlements" \
  "$CANDIDATE_APP" >/dev/null

LOG_FILE="$STATE_ROOT/ultra-dusk.log"
BOOTSTRAP_CAPTURE="$STATE_ROOT/ultra-dusk-bootstrap.png"

if [[ ! -f "$STATE_ROOT/fixture/release-0-4-ultra-dusk-theme-system-report.json" ]]; then
  /usr/bin/env \
    "HOME=$FIXTURE_HOME" \
    "ZDOTDIR=$FIXTURE_ZDOTDIR" \
    "ULTRA_TERMINAL_CONFIG_HOME=$STATE_ROOT/config" \
    "ULTRA_ICED_WINDOW_WIDTH=1440" \
    "ULTRA_ICED_WINDOW_HEIGHT=900" \
    "ULTRA_ICED_CAPTURE_PATH=$BOOTSTRAP_CAPTURE" \
    "$CANDIDATE_APP/Contents/MacOS/Ultra Terminal" \
    --theme "Ultra Dusk" \
    --ui-test-fixture "$STATE_ROOT/fixture" \
    --ui-workbench-scenario release-0-4-ultra-dusk-theme-system \
    >"$LOG_FILE" 2>&1
fi

open -n -F -a "$CANDIDATE_APP" \
  --stdout "$LOG_FILE" \
  --stderr "$LOG_FILE" \
  --env "HOME=$FIXTURE_HOME" \
  --env "ZDOTDIR=$FIXTURE_ZDOTDIR" \
  --env "ULTRA_TERMINAL_CONFIG_HOME=$STATE_ROOT/config" \
  --env "ULTRA_ICED_WINDOW_WIDTH=1440" \
  --env "ULTRA_ICED_WINDOW_HEIGHT=900" \
  --args \
  --theme "Ultra Dusk" \
  --ui-test-fixture "$STATE_ROOT/fixture" \
  --ui-workbench-scenario release-0-4-ultra-dusk-theme-system

APP_PID=""
for _ in $(seq 1 100); do
  APP_PID="$(pgrep -f -- "--ui-test-fixture $STATE_ROOT/fixture" | tail -n 1 || true)"
  [[ -n "$APP_PID" ]] && break
  sleep 0.1
done
if [[ -z "$APP_PID" ]]; then
  echo "Ultra Terminal did not launch. Log: $LOG_FILE" >&2
  exit 1
fi

# The theme review must expose the authored diagnostic-warning banner without
# asking the reviewer to manufacture an external edit. Wait until the app has
# opened the fixture editors, then advance README.md's disk revision. Selecting
# that editor tab now deterministically presents Keep Local / Reload Disk.
sleep 0.5
touch "$STATE_ROOT/fixture/ultra-dusk-theme-system/README.md"

echo "Ultra Dusk candidate running as PID $APP_PID"
echo "Persistent review root: $STATE_ROOT"
echo "App log: $LOG_FILE"
echo "Relaunch with:"
echo "  scripts/run_ultra_dusk_theme_fixture.sh --no-build --root '$STATE_ROOT'"
