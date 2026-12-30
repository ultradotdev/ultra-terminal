#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
APP_NAME="Ultra Terminal"
BIN="${ULTRA_TERMINAL_APP_BIN:-$ROOT/dist/$APP_NAME.app/Contents/MacOS/$APP_NAME}"
SCENARIO="${UI_DELIVERY_SCENARIO_ID:-terminal-performance}"
OUTPUT="$ROOT/artifacts/ui-delivery/captures/$SCENARIO.png"
WIDTH="${UI_DELIVERY_WIDTH:-1728}"
HEIGHT="${UI_DELIVERY_HEIGHT:-1117}"

case "${UI_DELIVERY_THEME:-dark}" in
  light) THEME="Catppuccin Latte" ;;
  *) THEME="Catppuccin Frappe" ;;
esac

if [[ ! -x "$BIN" ]]; then
  echo "Missing packaged executable: $BIN" >&2
  exit 1
fi

mkdir -p "$(dirname "$OUTPUT")"
STATE_ROOT="$(mktemp -d /private/tmp/ultra-iced-layer-5e.XXXXXX)"

cleanup() {
  rm -rf "$STATE_ROOT"
}
trap cleanup EXIT

env \
  ULTRA_TERMINAL_CONFIG_HOME="$STATE_ROOT/config" \
  ULTRA_TERMINAL_FONT="${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
  ULTRA_ICED_WINDOW_WIDTH="$WIDTH" \
  ULTRA_ICED_WINDOW_HEIGHT="$HEIGHT" \
  ULTRA_ICED_CAPTURE_PATH="$OUTPUT" \
  "$BIN" \
  --ui-test-fixture "$STATE_ROOT/fixture" \
  --ui-workbench-scenario "$SCENARIO" \
  --theme "$THEME"

if [[ ! -s "$OUTPUT" ]]; then
  echo "Capture was not written: $OUTPUT" >&2
  exit 1
fi

echo "Captured Layer 5E scenario '$SCENARIO' at $OUTPUT"
