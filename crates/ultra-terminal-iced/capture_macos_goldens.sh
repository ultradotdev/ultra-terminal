#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
APP_NAME="Ultra Terminal"
BIN="${ULTRA_TERMINAL_APP_BIN:-$ROOT/dist/$APP_NAME.app/Contents/MacOS/$APP_NAME}"
OUTPUT_DIR="${ULTRA_TERMINAL_GOLDEN_DIR:-$ROOT/artifacts/ux-refresh/iced-captures}"

if [[ ! -x "$BIN" ]]; then
  echo "Missing packaged executable: $BIN" >&2
  echo "Build it with: CODESIGN_IDENTITY=- bash crates/ultra-terminal-iced/build_macos_app.sh" >&2
  exit 1
fi

mkdir -p "$OUTPUT_DIR"
state_root="$(mktemp -d /private/tmp/ultra-iced-goldens.XXXXXX)"
fixture_root="$state_root/fixture"

cleanup() {
  rm -rf "$state_root"
}
trap cleanup EXIT

capture_fixture() {
  local name="$1"
  local width="$2"
  local height="$3"
  local inspector="$4"
  local surface="${5:-}"
  local theme="${6:-Catppuccin Frappe}"
  local inspector_fraction="${7:-}"
  local output="$OUTPUT_DIR/$name.png"
  local config="$state_root/config-$name"
  local args=(
    --ui-test-fixture "$fixture_root"
    --ui-inspector "$inspector"
    --theme "$theme"
  )

  if [[ -n "$surface" ]]; then
    args+=(--ui-surface "$surface")
  fi
  if [[ -n "$inspector_fraction" ]]; then
    args+=(--ui-inspector-fraction "$inspector_fraction")
  fi

  echo "Capturing $name at ${width}x${height}"
  env \
    ULTRA_TERMINAL_CONFIG_HOME="$config" \
    ULTRA_TERMINAL_FONT="${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
    ULTRA_ICED_WINDOW_WIDTH="$width" \
    ULTRA_ICED_WINDOW_HEIGHT="$height" \
    ULTRA_ICED_CAPTURE_PATH="$output" \
    "$BIN" "${args[@]}"

  if [[ ! -s "$output" ]]; then
    echo "Capture was not written: $output" >&2
    exit 1
  fi
}

capture_design_lab() {
  local name="design-lab-dark"
  local output="$OUTPUT_DIR/$name.png"

  echo "Capturing $name at 1440x1000"
  env \
    ULTRA_TERMINAL_CONFIG_HOME="$state_root/config-$name" \
    ULTRA_TERMINAL_FONT="${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
    ULTRA_ICED_WINDOW_WIDTH=1440 \
    ULTRA_ICED_WINDOW_HEIGHT=1000 \
    ULTRA_ICED_CAPTURE_PATH="$output" \
    "$BIN" --design-lab --theme "Catppuccin Frappe"

  if [[ ! -s "$output" ]]; then
    echo "Capture was not written: $output" >&2
    exit 1
  fi
}

capture_fixture "minimum-projects-overlay" 1200 720 files projects
capture_fixture "minimum-files-utility-overlay" 1200 720 files inspector-utility
capture_fixture "laptop-files-utility-overlay" 1440 900 files inspector-utility
capture_fixture "laptop-quick-open" 1440 900 files quick-open
capture_fixture "air15-command-palette" 1728 1117 files command-palette
capture_fixture "air15-preferences" 1728 1117 files preferences
capture_fixture "desktop-git-utility-overlay" 1920 1080 git inspector-utility
capture_fixture "desktop-git-confirmation" 1920 1080 git confirmation
capture_fixture \
  "desktop-large-git-utility-pinned" \
  2560 \
  1440 \
  git \
  inspector-utility \
  "Catppuccin Frappe" \
  0.56
capture_fixture "ultrawide-files-utility-pinned" 3440 1440 files inspector-utility
capture_fixture \
  "laptop-files-light" \
  1440 \
  900 \
  files \
  inspector-utility \
  "Catppuccin Latte"
capture_design_lab

echo "Packaged Iced capture matrix written to $OUTPUT_DIR"
