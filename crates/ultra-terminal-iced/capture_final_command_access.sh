#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
APP_NAME="Ultra Terminal"
APP_BUNDLE="${ULTRA_TERMINAL_APP_BUNDLE:-$ROOT/dist/$APP_NAME.app}"
SCENARIO_ID="${UI_DELIVERY_SCENARIO_ID:-desktop-dark}"
WIDTH="${UI_DELIVERY_WIDTH:-1728}"
HEIGHT="${UI_DELIVERY_HEIGHT:-1117}"
FIXTURE_STATE="${1:-picker}"

case "$FIXTURE_STATE" in
  header|picker) ;;
  *) echo "Unknown final command-access fixture state: $FIXTURE_STATE" >&2; exit 1 ;;
esac

case "${UI_DELIVERY_THEME:-dark}" in
  light) THEME="Catppuccin Latte" ;;
  *) THEME="Catppuccin Frappe" ;;
esac

OUTPUT="$ROOT/artifacts/ui-delivery/captures/final-command-access-$FIXTURE_STATE-$SCENARIO_ID.png"
REPORT="$ROOT/artifacts/ui-delivery/reports/final-native-menu-$SCENARIO_ID.json"
if [[ ! -x "$APP_BUNDLE/Contents/MacOS/$APP_NAME" ]]; then
  echo "Missing packaged executable: $APP_BUNDLE/Contents/MacOS/$APP_NAME" >&2
  exit 1
fi

mkdir -p "$(dirname "$OUTPUT")" "$(dirname "$REPORT")"
rm -f "$OUTPUT" "$REPORT"
STATE_ROOT="$(mktemp -d /private/tmp/ultra-iced-final-command-access.XXXXXX)"
CANDIDATE_APP="$STATE_ROOT/$APP_NAME.app"

cleanup() {
  rm -rf "$STATE_ROOT"
}
trap cleanup EXIT

ditto "$APP_BUNDLE" "$CANDIDATE_APP"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleIdentifier dev.ultra.terminal.test.final-command-access.p$$" \
  "$CANDIDATE_APP/Contents/Info.plist"
codesign --force --deep --options runtime --sign - \
  --entitlements "$ROOT/assets/UltraTerminal.entitlements" \
  "$CANDIDATE_APP" >/dev/null

FIXTURE_ARGS=(
  --ui-test-fixture "$STATE_ROOT/fixture"
  --ui-workbench-scenario final-command-access
  --theme "$THEME"
)
if [[ "$FIXTURE_STATE" == "picker" ]]; then
  FIXTURE_ARGS+=(--ui-surface project-picker)
fi

/usr/bin/env \
  "ULTRA_TERMINAL_CONFIG_HOME=$STATE_ROOT/config" \
  "ULTRA_TERMINAL_FONT=${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
  "ULTRA_ICED_WINDOW_WIDTH=$WIDTH" \
  "ULTRA_ICED_WINDOW_HEIGHT=$HEIGHT" \
  "ULTRA_ICED_CAPTURE_PATH=$OUTPUT" \
  "ULTRA_ICED_NATIVE_MENU_REPORT_PATH=$REPORT" \
  "$CANDIDATE_APP/Contents/MacOS/$APP_NAME" \
  "${FIXTURE_ARGS[@]}"

if [[ ! -s "$OUTPUT" ]]; then
  echo "Capture was not written: $OUTPUT" >&2
  exit 1
fi
if [[ ! -s "$REPORT" ]]; then
  echo "Native menu report was not written: $REPORT" >&2
  exit 1
fi

echo "Captured final command-access $FIXTURE_STATE at $OUTPUT"
echo "Recorded native menu projection at $REPORT"
