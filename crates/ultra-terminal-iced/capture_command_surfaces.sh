#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
APP_NAME="Ultra Terminal"
APP_BUNDLE="${ULTRA_TERMINAL_APP_BUNDLE:-$ROOT/dist/$APP_NAME.app}"
SCENARIO_ID="${UI_DELIVERY_SCENARIO_ID:-desktop-dark}"
WIDTH="${UI_DELIVERY_WIDTH:-1728}"
HEIGHT="${UI_DELIVERY_HEIGHT:-1117}"
FIXTURE_STATE="${1:-grouped}"

case "$FIXTURE_STATE" in
  grouped|filtered|disabled|context|theme|quick-open) ;;
  *) echo "Unknown command-surface fixture state: $FIXTURE_STATE" >&2; exit 1 ;;
esac

SURFACE="command-palette"
COMMAND_FIXTURE_STATE="$FIXTURE_STATE"
if [[ "$FIXTURE_STATE" == "quick-open" ]]; then
  SURFACE="quick-open"
  COMMAND_FIXTURE_STATE="grouped"
fi

case "${UI_DELIVERY_THEME:-dark}" in
  light) THEME="Catppuccin Latte" ;;
  *) THEME="Catppuccin Frappe" ;;
esac

OUTPUT="$ROOT/artifacts/ui-delivery/captures/layer-9a-command-$FIXTURE_STATE-$SCENARIO_ID.png"
if [[ ! -x "$APP_BUNDLE/Contents/MacOS/$APP_NAME" ]]; then
  echo "Missing packaged executable: $APP_BUNDLE/Contents/MacOS/$APP_NAME" >&2
  exit 1
fi

mkdir -p "$(dirname "$OUTPUT")"
rm -f "$OUTPUT"
STATE_ROOT="$(mktemp -d /private/tmp/ultra-iced-layer-9a-command.XXXXXX)"
CANDIDATE_APP="$STATE_ROOT/$APP_NAME.app"

cleanup() {
  rm -rf "$STATE_ROOT"
}
trap cleanup EXIT

ditto "$APP_BUNDLE" "$CANDIDATE_APP"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleIdentifier dev.ultra.terminal.test.layer9a-command.p$$" \
  "$CANDIDATE_APP/Contents/Info.plist"
codesign --force --deep --options runtime --sign - \
  --entitlements "$ROOT/assets/UltraTerminal.entitlements" \
  "$CANDIDATE_APP" >/dev/null

/usr/bin/env \
  "ULTRA_TERMINAL_CONFIG_HOME=$STATE_ROOT/config" \
  "ULTRA_TERMINAL_FONT=${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
  "ULTRA_ICED_WINDOW_WIDTH=$WIDTH" \
  "ULTRA_ICED_WINDOW_HEIGHT=$HEIGHT" \
  "ULTRA_ICED_CAPTURE_PATH=$OUTPUT" \
  "ULTRA_COMMAND_FIXTURE_STATE=$COMMAND_FIXTURE_STATE" \
  "$CANDIDATE_APP/Contents/MacOS/$APP_NAME" \
  --ui-test-fixture "$STATE_ROOT/fixture" \
  --ui-workbench-scenario comprehensive-command-surfaces \
  --ui-surface "$SURFACE" \
  --theme "$THEME"

if [[ ! -s "$OUTPUT" ]]; then
  echo "Capture was not written: $OUTPUT" >&2
  exit 1
fi

echo "Captured Layer 9A $FIXTURE_STATE command surface at $OUTPUT"
