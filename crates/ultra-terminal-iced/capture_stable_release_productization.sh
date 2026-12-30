#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
APP_NAME="Ultra Terminal"
APP_BUNDLE="${ULTRA_TERMINAL_APP_BUNDLE:-$ROOT/dist/$APP_NAME.app}"
SCENARIO_ID="${UI_DELIVERY_SCENARIO_ID:-desktop-dark}"
FIXTURE_STATE="${1:-migrated}"
WIDTH="${UI_DELIVERY_WIDTH:-1728}"
HEIGHT="${UI_DELIVERY_HEIGHT:-1117}"

case "$FIXTURE_STATE" in
  migrated) MIGRATION_SCENARIO="preview-only" ;;
  failure) MIGRATION_SCENARIO="corrupt" ;;
  *) echo "Unknown stable productization fixture state: $FIXTURE_STATE" >&2; exit 1 ;;
esac
case "${UI_DELIVERY_THEME:-dark}" in
  light) THEME="Catppuccin Latte" ;;
  *) THEME="Catppuccin Frappe" ;;
esac

OUTPUT="$ROOT/artifacts/ui-delivery/captures/stable-release-productization-$FIXTURE_STATE-$SCENARIO_ID.png"
REPORT="$ROOT/artifacts/ui-delivery/reports/stable-release-productization-$FIXTURE_STATE-$SCENARIO_ID.json"
if [[ ! -x "$APP_BUNDLE/Contents/MacOS/$APP_NAME" ]]; then
  echo "Missing packaged executable: $APP_BUNDLE/Contents/MacOS/$APP_NAME" >&2
  exit 1
fi

mkdir -p "$(dirname "$OUTPUT")" "$(dirname "$REPORT")"
rm -f "$OUTPUT" "$REPORT"
STATE_ROOT="$(mktemp -d /private/tmp/ultra-terminal-gate-e-capture.XXXXXX)"
CANDIDATE_APP="$STATE_ROOT/$APP_NAME.app"
cleanup() {
  rm -rf "$STATE_ROOT"
}
trap cleanup EXIT

ditto "$APP_BUNDLE" "$CANDIDATE_APP"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleIdentifier dev.ultra.terminal.test.gate-e.$FIXTURE_STATE.p$$" \
  "$CANDIDATE_APP/Contents/Info.plist"
codesign --force --deep --options runtime --sign - \
  --entitlements "$ROOT/assets/UltraTerminal.entitlements" \
  "$CANDIDATE_APP" >/dev/null

/usr/bin/env \
  "ULTRA_GATE_E_MIGRATION_SCENARIO=$MIGRATION_SCENARIO" \
  "ULTRA_TERMINAL_FONT=${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
  "ULTRA_ICED_WINDOW_WIDTH=$WIDTH" \
  "ULTRA_ICED_WINDOW_HEIGHT=$HEIGHT" \
  "ULTRA_ICED_CAPTURE_PATH=$OUTPUT" \
  "$CANDIDATE_APP/Contents/MacOS/$APP_NAME" \
  --ui-test-fixture "$STATE_ROOT/fixture" \
  --ui-workbench-scenario stable-release-productization \
  --theme "$THEME"

cp "$STATE_ROOT/fixture/stable-release-productization-report.json" "$REPORT"
if [[ ! -s "$OUTPUT" || ! -s "$REPORT" ]]; then
  echo "Stable productization capture or report was not written" >&2
  exit 1
fi

echo "Captured stable productization at $OUTPUT"
echo "Recorded stable productization fixture at $REPORT"
