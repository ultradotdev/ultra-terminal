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
OUTPUT="$ROOT/artifacts/ui-delivery/captures/zsh-command-history-continuity.png"
REPORT="$ROOT/artifacts/ui-delivery/reports/zsh-command-history-continuity.json"

if [[ ! -x "$APP_BUNDLE/Contents/MacOS/$APP_NAME" ]]; then
  echo "Missing packaged executable: $APP_BUNDLE/Contents/MacOS/$APP_NAME" >&2
  exit 1
fi

if [[ -n "${ULTRA_ZSH_HISTORY_REVIEW_ROOT:-}" ]]; then
  STATE_ROOT="$ULTRA_ZSH_HISTORY_REVIEW_ROOT"
  mkdir -p "$STATE_ROOT"
else
  STATE_ROOT="$(mktemp -d /private/tmp/ultra-iced-layer-5d-zsh-history.XXXXXX)"
fi
HOME_ROOT="$STATE_ROOT/home"
CONFIG_ROOT="$STATE_ROOT/config"
FIXTURE_ROOT="$STATE_ROOT/fixture"
CANDIDATE_APP="$STATE_ROOT/$APP_NAME.app"
mkdir -p "$HOME_ROOT" "$CONFIG_ROOT" "$FIXTURE_ROOT"
mkdir -p \
  "$HOME_ROOT/Library/Application Support" \
  "$HOME_ROOT/Library/Caches" \
  "$HOME_ROOT/Library/Preferences"

if [[ ! -x "$CANDIDATE_APP/Contents/MacOS/$APP_NAME" ]]; then
  ditto "$APP_BUNDLE" "$CANDIDATE_APP"
  BUNDLE_SUFFIX="$(basename "$STATE_ROOT" | tr -cd '[:alnum:]')"
  /usr/libexec/PlistBuddy -c \
    "Set :CFBundleIdentifier dev.ultra.terminal.test.layer5d.zsh-history.$BUNDLE_SUFFIX" \
    "$CANDIDATE_APP/Contents/Info.plist"
  codesign --force --deep --options runtime --sign - \
    --entitlements "$ROOT/assets/UltraTerminal.entitlements" \
    "$CANDIDATE_APP" >/dev/null
  REGISTERED=0
  for _ in 1 2 3 4 5; do
    if /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister \
      -f "$CANDIDATE_APP" >/dev/null 2>&1; then
      REGISTERED=1
      break
    fi
    sleep 0.1
  done
  if [[ "$REGISTERED" -ne 1 ]]; then
    echo "Could not register the isolated fixture application" >&2
    exit 1
  fi
fi

if [[ ! -f "$HOME_ROOT/.zshrc" ]]; then
  printf '%s\n' \
    'PROMPT="layer5d-history %1~ %# "' \
    'if command -v starship >/dev/null 2>&1 && [[ -f "${ULTRA_LAYER5D_STARSHIP_CONFIG:-}" ]]; then' \
    '  export STARSHIP_CONFIG="$ULTRA_LAYER5D_STARSHIP_CONFIG"' \
    '  eval "$(starship init zsh)"' \
    'fi' > "$HOME_ROOT/.zshrc"
fi

CAPTURE_ENV=("ULTRA_ICED_LIVE_REVIEW=1")
if [[ "$MODE" == "capture" ]]; then
  mkdir -p "$(dirname "$OUTPUT")" "$(dirname "$REPORT")"
  rm -f "$OUTPUT" "$REPORT"
  CAPTURE_ENV=("ULTRA_ICED_CAPTURE_PATH=$OUTPUT")
fi

echo "Layer 5D review root: $STATE_ROOT"
echo "Reuse this root for launch two: ULTRA_ZSH_HISTORY_REVIEW_ROOT=$STATE_ROOT"

/usr/bin/open -W -n \
  --env "HOME=$HOME_ROOT" \
  --env "SHELL=/bin/zsh" \
  --env "ULTRA_TERMINAL_CONFIG_HOME=$CONFIG_ROOT" \
  --env "ULTRA_LAYER5D_STARSHIP_CONFIG=$ROOT/context/starship.toml" \
  --env "ULTRA_TERMINAL_FONT=${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
  --env "${CAPTURE_ENV[0]}" \
  -a "$CANDIDATE_APP" \
  --args \
  --ui-test-fixture "$FIXTURE_ROOT" \
  --ui-workbench-scenario zsh-command-history-continuity \
  --theme "Catppuccin Frappe"

if [[ ! -s "$FIXTURE_ROOT/zsh-command-history-continuity-report.json" ]]; then
  echo "Zsh history continuity report was not written" >&2
  exit 1
fi

if [[ "$MODE" == "capture" ]]; then
  if [[ ! -s "$OUTPUT" ]]; then
    echo "Capture was not written: $OUTPUT" >&2
    exit 1
  fi
  cp "$FIXTURE_ROOT/zsh-command-history-continuity-report.json" "$REPORT"
  echo "Captured Layer 5D Zsh history candidate at $OUTPUT"
  echo "Recorded command-free fixture report at $REPORT"
  if [[ -z "${ULTRA_ZSH_HISTORY_REVIEW_ROOT:-}" ]]; then
    rm -rf "$STATE_ROOT"
  fi
else
  echo "Closed Layer 5D review launch. Reuse $STATE_ROOT for the second launch."
fi
