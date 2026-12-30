#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
APP_NAME="Ultra Terminal"
APP_BUNDLE="${ULTRA_TERMINAL_APP_BUNDLE:-$ROOT/dist/$APP_NAME.app}"
SCENARIO="${UI_DELIVERY_SCENARIO_ID:-editor-document-views}"
OUTPUT="$ROOT/artifacts/ui-delivery/captures/$SCENARIO.png"
WIDTH="${UI_DELIVERY_WIDTH:-1728}"
HEIGHT="${UI_DELIVERY_HEIGHT:-1117}"

case "${UI_DELIVERY_THEME:-dark}" in
  light) THEME="Catppuccin Latte" ;;
  *) THEME="Catppuccin Frappe" ;;
esac

if [[ ! -x "$APP_BUNDLE/Contents/MacOS/$APP_NAME" ]]; then
  echo "Missing packaged executable: $APP_BUNDLE/Contents/MacOS/$APP_NAME" >&2
  exit 1
fi

mkdir -p "$(dirname "$OUTPUT")"
rm -f "$OUTPUT"
STATE_ROOT="$(mktemp -d /private/tmp/ultra-iced-layer-7a.XXXXXX)"
CANDIDATE_APP="$STATE_ROOT/$APP_NAME.app"

cleanup() {
  rm -rf "$STATE_ROOT"
}
trap cleanup EXIT

# Use a capture-specific bundle identity so LaunchServices never reuses or
# rejects another running Ultra Terminal bundle during delivery gates.
ditto "$APP_BUNDLE" "$CANDIDATE_APP"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleIdentifier dev.ultra.terminal.test.capture.p$$" \
  "$CANDIDATE_APP/Contents/Info.plist"
codesign --force --deep --options runtime --sign - \
  --entitlements "$ROOT/assets/UltraTerminal.entitlements" \
  "$CANDIDATE_APP" >/dev/null

/usr/bin/open -W -n \
  --env "ULTRA_TERMINAL_CONFIG_HOME=$STATE_ROOT/config" \
  --env "ULTRA_TERMINAL_FONT=${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
  --env "ULTRA_ICED_WINDOW_WIDTH=$WIDTH" \
  --env "ULTRA_ICED_WINDOW_HEIGHT=$HEIGHT" \
  --env "ULTRA_ICED_CAPTURE_PATH=$OUTPUT" \
  -a "$CANDIDATE_APP" \
  --args \
  --ui-test-fixture "$STATE_ROOT/fixture" \
  --ui-workbench-scenario "$SCENARIO" \
  --theme "$THEME"

if [[ ! -s "$OUTPUT" ]]; then
  echo "Capture was not written: $OUTPUT" >&2
  exit 1
fi

echo "Captured Layer 7A candidate at $OUTPUT"
