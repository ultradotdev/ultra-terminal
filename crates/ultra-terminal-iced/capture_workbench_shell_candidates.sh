#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
APP_NAME="Ultra Terminal"
BIN="${ULTRA_TERMINAL_APP_BIN:-$ROOT/dist/$APP_NAME.app/Contents/MacOS/$APP_NAME}"
OUTPUT_DIR="${ULTRA_TERMINAL_CANDIDATE_DIR:-/private/tmp/ultra-terminal-layer-2-candidates}"

if [[ ! -x "$BIN" ]]; then
  echo "Missing packaged executable: $BIN" >&2
  echo "Build it with: bash crates/ultra-terminal-iced/build_macos_app.sh" >&2
  exit 1
fi

mkdir -p "$OUTPUT_DIR"
state_root="$(mktemp -d /private/tmp/ultra-iced-layer-2.XXXXXX)"

cleanup() {
  rm -rf "$state_root"
}
trap cleanup EXIT

capture_scenario() {
  local name="$1"
  local scenario="$2"
  local width="$3"
  local height="$4"
  local theme="$5"
  local output="$OUTPUT_DIR/$name.png"

  echo "Capturing $name at ${width}x${height}"
  env \
    ULTRA_TERMINAL_CONFIG_HOME="$state_root/config-$name" \
    ULTRA_TERMINAL_FONT="${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
    ULTRA_ICED_WINDOW_WIDTH="$width" \
    ULTRA_ICED_WINDOW_HEIGHT="$height" \
    ULTRA_ICED_CAPTURE_PATH="$output" \
    "$BIN" \
    --ui-test-fixture "$state_root/fixture-$name" \
    --ui-workbench-scenario "$scenario" \
    --theme "$theme"

  if [[ ! -s "$output" ]]; then
    echo "Capture was not written: $output" >&2
    exit 1
  fi
}

capture_scenario \
  "dark-1200-files-empty" \
  "workbench-shell-files-empty" \
  1200 \
  720 \
  "Catppuccin Frappe"
capture_scenario \
  "dark-1200-files-one" \
  "workbench-shell-files-one" \
  1200 \
  720 \
  "Catppuccin Frappe"
capture_scenario \
  "dark-1728-files-many" \
  "workbench-shell-files-many" \
  1728 \
  1117 \
  "Catppuccin Frappe"
capture_scenario \
  "dark-1728-files-overflow" \
  "workbench-shell-files-overflow" \
  1728 \
  1117 \
  "Catppuccin Frappe"
capture_scenario \
  "dark-1728-no-git" \
  "workbench-shell-no-git" \
  1728 \
  1117 \
  "Catppuccin Frappe"
capture_scenario \
  "dark-1728-terminal" \
  "workbench-shell-terminal" \
  1728 \
  1117 \
  "Catppuccin Frappe"
capture_scenario \
  "dark-2560-git" \
  "workbench-shell-git" \
  2560 \
  1440 \
  "Catppuccin Frappe"
capture_scenario \
  "light-1200-files-one" \
  "workbench-shell-files-one" \
  1200 \
  720 \
  "Catppuccin Latte"
capture_scenario \
  "light-1728-files-overflow" \
  "workbench-shell-files-overflow" \
  1728 \
  1117 \
  "Catppuccin Latte"
capture_scenario \
  "light-2560-git" \
  "workbench-shell-git" \
  2560 \
  1440 \
  "Catppuccin Latte"

echo "Layer 2 packaged candidates written to $OUTPUT_DIR"
