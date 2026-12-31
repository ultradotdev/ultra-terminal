#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="Ultra Terminal"
SOURCE_APP="${ULTRA_TERMINAL_APP_BUNDLE:-$ROOT/dist/$APP_NAME.app}"
DURATION_SECONDS="${ULTRA_TERMINAL_LIVENESS_DURATION_SECONDS:-60}"
SAMPLE_INTERVAL_SECONDS="${ULTRA_TERMINAL_LIVENESS_SAMPLE_INTERVAL_SECONDS:-10}"
REPORT_PATH="${ULTRA_TERMINAL_LIVENESS_REPORT_PATH:-$ROOT/artifacts/ui-delivery/reports/stable-release-productization-liveness-smoke.json}"

if [[ ! "$DURATION_SECONDS" =~ ^[0-9]+$ ]] || (( DURATION_SECONDS < 30 )); then
  echo "ULTRA_TERMINAL_LIVENESS_DURATION_SECONDS must be an integer of at least 30" >&2
  exit 2
fi
if [[ ! "$SAMPLE_INTERVAL_SECONDS" =~ ^[0-9]+$ ]] || (( SAMPLE_INTERVAL_SECONDS < 5 )); then
  echo "ULTRA_TERMINAL_LIVENESS_SAMPLE_INTERVAL_SECONDS must be an integer of at least 5" >&2
  exit 2
fi
if [[ ! -x "$SOURCE_APP/Contents/MacOS/$APP_NAME" ]]; then
  echo "Missing packaged executable: $SOURCE_APP/Contents/MacOS/$APP_NAME" >&2
  exit 1
fi
if ! codesign --verify --deep --strict "$SOURCE_APP" >/dev/null 2>&1; then
  echo "The packaged application does not have a valid signature" >&2
  exit 1
fi

STATE_ROOT="$(mktemp -d /private/tmp/ultra-terminal-signed-liveness.XXXXXX)"
CANDIDATE_APP="$STATE_ROOT/$APP_NAME.app"
APP_LOG="$STATE_ROOT/app.log"
SAMPLES_TSV="$STATE_ROOT/samples.tsv"
SAMPLES_JSON="$STATE_ROOT/samples.json"
FIXTURE_ROOT="$STATE_ROOT/fixture"
FIXTURE_REPORT="$FIXTURE_ROOT/stable-release-productization-report.json"
APP_PID=""

cleanup() {
  if [[ -n "$APP_PID" ]] && kill -0 "$APP_PID" 2>/dev/null; then
    kill -TERM "$APP_PID" 2>/dev/null || true
    wait "$APP_PID" 2>/dev/null || true
  fi
  rm -rf "$STATE_ROOT"
}
trap cleanup EXIT

mkdir -p "$FIXTURE_ROOT" "$(dirname "$REPORT_PATH")"
ditto "$SOURCE_APP" "$CANDIDATE_APP"
# Preserve the Developer ID of the app and its nested Sparkle code. The
# explicit fixture root isolates workspace state from the installed app.
if [[ ! -d "$CANDIDATE_APP/Contents/Frameworks/Sparkle.framework" ]]; then
  /usr/libexec/PlistBuddy -c \
    "Set :CFBundleIdentifier dev.ultra.terminal.test.gate-e-liveness.p$$" \
    "$CANDIDATE_APP/Contents/Info.plist"
  codesign --force --deep --options runtime --sign - \
    --entitlements "$ROOT/assets/UltraTerminal.entitlements" \
    "$CANDIDATE_APP" >/dev/null
fi
codesign --verify --deep --strict "$CANDIDATE_APP"

/usr/bin/env \
  "ULTRA_GATE_E_MIGRATION_SCENARIO=preview-only" \
  "ULTRA_TERMINAL_FONT=${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
  "ULTRA_ICED_WINDOW_WIDTH=1440" \
  "ULTRA_ICED_WINDOW_HEIGHT=900" \
  "$CANDIDATE_APP/Contents/MacOS/$APP_NAME" \
  -SUEnableAutomaticChecks NO -SUHasLaunchedBefore NO \
  --ui-test-fixture "$FIXTURE_ROOT" \
  --ui-workbench-scenario stable-release-productization \
  --theme "Catppuccin Frappe" \
  >"$APP_LOG" 2>&1 &
APP_PID=$!

for _ in {1..80}; do
  if ! kill -0 "$APP_PID" 2>/dev/null; then
    echo "The signed application exited during startup" >&2
    exit 1
  fi
  if [[ -s "$FIXTURE_REPORT" ]]; then
    break
  fi
  sleep 0.25
done
if [[ ! -s "$FIXTURE_REPORT" ]]; then
  echo "The signed application did not initialize its production-backed fixture" >&2
  exit 1
fi

start_epoch="$(date +%s)"
start_utc="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
while true; do
  now_epoch="$(date +%s)"
  elapsed=$((now_epoch - start_epoch))
  if (( elapsed >= DURATION_SECONDS )); then
    break
  fi
  if ! kill -0 "$APP_PID" 2>/dev/null; then
    echo "The signed application exited after ${elapsed}s" >&2
    exit 1
  fi
  rss_kib="$(ps -o rss= -p "$APP_PID" | awk '{print $1 + 0}')"
  cpu_percent="$(ps -o %cpu= -p "$APP_PID" | awk '{print $1 + 0}')"
  thread_count="$(ps -M -p "$APP_PID" | awk 'NR > 1 {count++} END {print count + 0}')"
  fd_count="$(lsof -p "$APP_PID" 2>/dev/null | awk 'NR > 1 {count++} END {print count + 0}')"
  child_count="$(pgrep -P "$APP_PID" 2>/dev/null | awk 'END {print NR + 0}' || true)"
  printf '%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$elapsed" "$rss_kib" "$cpu_percent" "$thread_count" "$fd_count" "$child_count" \
    >>"$SAMPLES_TSV"
  sleep "$SAMPLE_INTERVAL_SECONDS"
done

if ! kill -0 "$APP_PID" 2>/dev/null; then
  echo "The signed application exited at the liveness boundary" >&2
  exit 1
fi

end_utc="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
actual_duration=$(( $(date +%s) - start_epoch ))
panic_signals="$(rg -i -c 'panicked at|fatal error|segmentation fault' "$APP_LOG" 2>/dev/null || true)"
panic_signals="${panic_signals:-0}"

jq -Rn '
  [inputs | split("\t") | {
    elapsed_seconds: (.[0] | tonumber),
    rss_kib: (.[1] | tonumber),
    cpu_percent: (.[2] | tonumber),
    thread_count: (.[3] | tonumber),
    fd_count: (.[4] | tonumber),
    child_process_count: (.[5] | tonumber)
  }]
' <"$SAMPLES_TSV" >"$SAMPLES_JSON"

jq -n \
  --arg started_at "$start_utc" \
  --arg completed_at "$end_utc" \
  --argjson requested_duration_seconds "$DURATION_SECONDS" \
  --argjson actual_duration_seconds "$actual_duration" \
  --argjson panic_signals "$panic_signals" \
  --slurpfile samples "$SAMPLES_JSON" \
  '{
    schema_version: 1,
    fixture: "stable-release-productization",
    check: "signed-app-liveness-smoke",
    production_path: true,
    signed_candidate: true,
    fixture_initialized: true,
    started_at: $started_at,
    completed_at: $completed_at,
    requested_duration_seconds: $requested_duration_seconds,
    actual_duration_seconds: $actual_duration_seconds,
    privacy: {
      transcript_contents_recorded: false,
      credentials_recorded: false,
      file_paths_recorded: false
    },
    failures: {
      unexpected_exit: false,
      panic_signals: $panic_signals
    },
    samples: $samples[0]
  }
' >"$REPORT_PATH"

if (( panic_signals > 0 )); then
  echo "Signed-app liveness smoke found a panic signal; see $REPORT_PATH" >&2
  exit 1
fi

echo "Signed-app liveness smoke passed: $REPORT_PATH"
