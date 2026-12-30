#!/usr/bin/env bash
set -euo pipefail

MODE="capture"
if [[ "${1:-}" == "--launch" ]]; then
  MODE="launch"
  shift
fi
if [[ "$#" -ne 0 ]]; then
  echo "Usage: $0 [--launch]" >&2
  exit 2
fi

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
APP_NAME="Ultra Terminal"
APP_BUNDLE="${ULTRA_TERMINAL_APP_BUNDLE:-$ROOT/dist/$APP_NAME.app}"
SCENARIO_ID="${UI_DELIVERY_SCENARIO_ID:-desktop-dark}"
OUTPUT="$ROOT/artifacts/ui-delivery/captures/$SCENARIO_ID.png"
REPORT="$ROOT/artifacts/ui-delivery/reports/$SCENARIO_ID-terminal-tui-compatibility.json"
WIDTH="${UI_DELIVERY_WIDTH:-1728}"
HEIGHT="${UI_DELIVERY_HEIGHT:-1117}"

case "${UI_DELIVERY_THEME:-dark}" in
  light) THEME="Catppuccin Latte" ;;
  *) THEME="Catppuccin Frappe" ;;
esac

case "$SCENARIO_ID" in
  narrow-dark) FIXTURE_STAGE=5 ;;
  desktop-dark) FIXTURE_STAGE=2 ;;
  desktop-light) FIXTURE_STAGE=1 ;;
  ultrawide-light) FIXTURE_STAGE=6 ;;
  *) FIXTURE_STAGE=1 ;;
esac
FIXTURE_STAGE="${ULTRA_TUI_COMPAT_STAGE_OVERRIDE:-$FIXTURE_STAGE}"

if [[ ! -x "$APP_BUNDLE/Contents/MacOS/$APP_NAME" ]]; then
  echo "Missing packaged executable: $APP_BUNDLE/Contents/MacOS/$APP_NAME" >&2
  exit 1
fi

mkdir -p "$(dirname "$REPORT")"
rm -f "$REPORT"
CAPTURE_ENV=("ULTRA_ICED_LIVE_REVIEW=1")
if [[ "$MODE" == "capture" ]]; then
  mkdir -p "$(dirname "$OUTPUT")"
  rm -f "$OUTPUT"
  CAPTURE_ENV=("ULTRA_ICED_CAPTURE_PATH=$OUTPUT")
fi
STATE_ROOT="$(mktemp -d /private/tmp/ultra-iced-layer-5h-tui.XXXXXX)"
CANDIDATE_APP="$STATE_ROOT/$APP_NAME.app"

cleanup() {
  rm -rf "$STATE_ROOT"
}
trap cleanup EXIT

ditto "$APP_BUNDLE" "$CANDIDATE_APP"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleIdentifier dev.ultra.terminal.test.layer5h-tui.p$$" \
  "$CANDIDATE_APP/Contents/Info.plist"
codesign --force --deep --options runtime --sign - \
  --entitlements "$ROOT/assets/UltraTerminal.entitlements" \
  "$CANDIDATE_APP" >/dev/null

/usr/bin/env \
  "ULTRA_TERMINAL_CONFIG_HOME=$STATE_ROOT/config" \
  "ULTRA_TERMINAL_FONT=${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
  "ULTRA_ICED_WINDOW_WIDTH=$WIDTH" \
  "ULTRA_ICED_WINDOW_HEIGHT=$HEIGHT" \
  "${CAPTURE_ENV[@]}" \
  "ULTRA_TUI_COMPAT_STAGE=$FIXTURE_STAGE" \
  "$CANDIDATE_APP/Contents/MacOS/$APP_NAME" \
  --ui-test-fixture "$STATE_ROOT/fixture" \
  --ui-workbench-scenario terminal-tui-compatibility \
  --theme "$THEME"

if [[ "$MODE" == "capture" && ! -s "$OUTPUT" ]]; then
  echo "Capture was not written: $OUTPUT" >&2
  exit 1
fi
if [[ ! -s "$STATE_ROOT/fixture/terminal-tui-compatibility-report.json" ]]; then
  echo "Compatibility report was not written" >&2
  exit 1
fi
cp "$STATE_ROOT/fixture/terminal-tui-compatibility-report.json" "$REPORT"

if [[ "$MODE" == "capture" ]]; then
  echo "Captured Layer 5H terminal compatibility candidate at $OUTPUT"
else
  echo "Closed the interactive Layer 5H terminal compatibility candidate"
fi
echo "Recorded sanitized compatibility report at $REPORT"
