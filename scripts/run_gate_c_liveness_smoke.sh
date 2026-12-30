#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CRATE_ROOT="$ROOT/crates/ultra-terminal-iced"
APP_NAME="Ultra Terminal"
SOURCE_APP="${ULTRA_TERMINAL_APP_BUNDLE:-$ROOT/dist/$APP_NAME.app}"
DURATION_SECONDS="${GATE_C_LIVENESS_DURATION_SECONDS:-120}"
SAMPLE_INTERVAL_SECONDS="${GATE_C_LIVENESS_SAMPLE_INTERVAL_SECONDS:-10}"
REPORT_PATH="${GATE_C_LIVENESS_REPORT_PATH:-$ROOT/artifacts/ui-delivery/reports/final-ux-stabilization-gate-c-liveness-smoke.json}"

if [[ ! "$DURATION_SECONDS" =~ ^[0-9]+$ ]] || (( DURATION_SECONDS < 60 )); then
  echo "GATE_C_LIVENESS_DURATION_SECONDS must be an integer of at least 60" >&2
  exit 2
fi
if [[ ! "$SAMPLE_INTERVAL_SECONDS" =~ ^[0-9]+$ ]] || (( SAMPLE_INTERVAL_SECONDS < 5 )); then
  echo "GATE_C_LIVENESS_SAMPLE_INTERVAL_SECONDS must be an integer of at least 5" >&2
  exit 2
fi
if [[ ! -x "$SOURCE_APP/Contents/MacOS/$APP_NAME" ]]; then
  echo "Missing packaged executable: $SOURCE_APP/Contents/MacOS/$APP_NAME" >&2
  exit 1
fi
if ! codesign --verify --deep --strict "$SOURCE_APP" >/dev/null 2>&1; then
  echo "The packaged Gate C application does not have a valid signature" >&2
  exit 1
fi

accessibility_enabled="$(osascript -e 'tell application "System Events" to get UI elements enabled' 2>/dev/null || true)"
if [[ "$accessibility_enabled" != "true" ]]; then
  echo "Gate C liveness automation requires temporary macOS Accessibility access" >&2
  exit 2
fi

STATE_ROOT="$(mktemp -d /private/tmp/ultra-iced-gate-c-liveness.XXXXXX)"
CANDIDATE_APP="$STATE_ROOT/$APP_NAME.app"
APP_LOG="$STATE_ROOT/app.log"
SAMPLES_TSV="$STATE_ROOT/samples.tsv"
SAMPLES_JSON="$STATE_ROOT/samples.json"
CONFIG_ROOT="$STATE_ROOT/config"
FIXTURE_ROOT="$STATE_ROOT/fixture"
PRIMARY_PROJECT="$FIXTURE_ROOT/final-ux-stabilization-gate-c"
SECONDARY_PROJECT="$FIXTURE_ROOT/gate-c-liveness-secondary"
APP_PID=""

cleanup() {
  if [[ -n "$APP_PID" ]] && kill -0 "$APP_PID" 2>/dev/null; then
    kill -TERM "$APP_PID" 2>/dev/null || true
    sleep 1
    if kill -0 "$APP_PID" 2>/dev/null; then
      kill -KILL "$APP_PID" 2>/dev/null || true
    fi
    wait "$APP_PID" 2>/dev/null || true
  fi
  rm -rf "$STATE_ROOT"
}
trap cleanup EXIT

mkdir -p "$CONFIG_ROOT" "$FIXTURE_ROOT" "$SECONDARY_PROJECT" "$(dirname "$REPORT_PATH")"
printf '# Gate C liveness secondary project\n' >"$SECONDARY_PROJECT/README.md"
jq -n \
  --arg default_directory "$FIXTURE_ROOT" \
  '{schema_version: 3, default_directory: $default_directory, shortcut_overrides: {}}' \
  >"$CONFIG_ROOT/config.json"

ditto "$SOURCE_APP" "$CANDIDATE_APP"
/usr/libexec/PlistBuddy -c \
  "Set :CFBundleIdentifier dev.ultra.terminal.test.gate-c-liveness.p$$" \
  "$CANDIDATE_APP/Contents/Info.plist"
codesign --force --deep --options runtime --sign - \
  --entitlements "$ROOT/assets/UltraTerminal.entitlements" \
  "$CANDIDATE_APP" >/dev/null
codesign --verify --deep --strict "$CANDIDATE_APP"

/usr/bin/env \
  "ULTRA_TERMINAL_CONFIG_HOME=$CONFIG_ROOT" \
  "ULTRA_TERMINAL_FONT=${ULTRA_ICED_GOLDEN_FONT:-Menlo}" \
  "ULTRA_ICED_WINDOW_WIDTH=1728" \
  "ULTRA_ICED_WINDOW_HEIGHT=1117" \
  "$CANDIDATE_APP/Contents/MacOS/$APP_NAME" \
  --ui-test-fixture "$FIXTURE_ROOT" \
  --ui-workbench-scenario final-ux-stabilization-gate-c \
  --theme "Catppuccin Frappe" \
  >"$APP_LOG" 2>&1 &
APP_PID=$!

for _ in {1..80}; do
  if ! kill -0 "$APP_PID" 2>/dev/null; then
    echo "The signed Gate C app exited during startup" >&2
    exit 1
  fi
  if osascript - "$APP_PID" <<'APPLESCRIPT' 2>/dev/null | grep -q true
on run argv
  set targetPid to (item 1 of argv) as integer
  tell application "System Events"
    return exists (first application process whose unix id is targetPid)
  end tell
end run
APPLESCRIPT
  then
    break
  fi
  sleep 0.25
done

if ! kill -0 "$APP_PID" 2>/dev/null; then
  echo "The signed Gate C app did not remain alive after startup" >&2
  exit 1
fi

run_palette_command() {
  local query="$1"
  osascript - "$APP_PID" "$query" <<'APPLESCRIPT' >/dev/null
on run argv
  set targetPid to (item 1 of argv) as integer
  set commandQuery to item 2 of argv
  tell application "System Events"
    tell (first application process whose unix id is targetPid)
      set frontmost to true
      key code 35 using {command down, shift down}
      delay 0.35
      keystroke commandQuery
      delay 0.35
      key code 36
      delay 0.5
    end tell
  end tell
end run
APPLESCRIPT
}

open_project() {
  local project_name="$1"
  osascript - "$APP_PID" "$project_name" <<'APPLESCRIPT' >/dev/null
on run argv
  set targetPid to (item 1 of argv) as integer
  set projectName to item 2 of argv
  tell application "System Events"
    tell (first application process whose unix id is targetPid)
      set frontmost to true
      key code 35 using {command down}
      delay 0.35
      keystroke projectName
      delay 0.35
      key code 36
      delay 0.75
    end tell
  end tell
end run
APPLESCRIPT
}

resize_window() {
  local width="$1"
  local height="$2"
  osascript - "$APP_PID" "$width" "$height" <<'APPLESCRIPT' >/dev/null
on run argv
  set targetPid to (item 1 of argv) as integer
  set targetWidth to (item 2 of argv) as integer
  set targetHeight to (item 3 of argv) as integer
  tell application "System Events"
    tell (first application process whose unix id is targetPid)
      set frontmost to true
      set size of first window to {targetWidth, targetHeight}
    end tell
  end tell
end run
APPLESCRIPT
}

type_terminal_probe() {
  local tick="$1"
  osascript - "$APP_PID" "$tick" <<'APPLESCRIPT' >/dev/null
on run argv
  set targetPid to (item 1 of argv) as integer
  set tickNumber to item 2 of argv
  tell application "System Events"
    tell (first application process whose unix id is targetPid)
      set frontmost to true
      keystroke "printf 'gate-c-liveness-tick-" & tickNumber & "\\n'"
      key code 36
      delay 0.25
    end tell
  end tell
end run
APPLESCRIPT
}

start_epoch="$(date +%s)"
start_utc="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
resize_attempts=0
resize_failures=0
palette_actions=0
palette_failures=0
project_switches=0
project_switch_failures=0
terminal_probes=0
suspend_cycles=0
filesystem_mutations=0
cycle=0
narrow_checked=false
project_switch_checked=false
second_terminal_checked=false
resume_checked=false

run_palette_command "Split Right" && palette_actions=$((palette_actions + 1)) || palette_failures=$((palette_failures + 1))
run_palette_command "New Terminal" && palette_actions=$((palette_actions + 1)) || palette_failures=$((palette_failures + 1))
type_terminal_probe 0 && terminal_probes=$((terminal_probes + 1)) || true

while true; do
  now_epoch="$(date +%s)"
  elapsed=$((now_epoch - start_epoch))
  if (( elapsed >= DURATION_SECONDS )); then
    break
  fi
  if ! kill -0 "$APP_PID" 2>/dev/null; then
    echo "The signed Gate C app exited after ${elapsed}s" >&2
    exit 1
  fi

  rss_kib="$(ps -o rss= -p "$APP_PID" | awk '{print $1 + 0}')"
  cpu_percent="$(ps -o %cpu= -p "$APP_PID" | awk '{print $1 + 0}')"
  thread_count="$(ps -M -p "$APP_PID" | awk 'NR > 1 {count++} END {print count + 0}')"
  fd_count="$(lsof -p "$APP_PID" 2>/dev/null | awk 'NR > 1 {count++} END {print count + 0}')"
  child_count="$(pgrep -P "$APP_PID" 2>/dev/null | awk 'END {print NR + 0}')"
  git_changes=0
  if [[ -d "$PRIMARY_PROJECT/.git" ]]; then
    git_changes="$(git -C "$PRIMARY_PROJECT" status --porcelain | awk 'END {print NR + 0}')"
  fi
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$elapsed" "$rss_kib" "$cpu_percent" "$thread_count" "$fd_count" "$child_count" "$git_changes" \
    >>"$SAMPLES_TSV"

  cycle=$((cycle + 1))
  if (( elapsed >= 25 )) && [[ "$narrow_checked" == false ]]; then
    narrow_checked=true
    resize_window 1260 760 && resize_attempts=$((resize_attempts + 1)) || {
      resize_attempts=$((resize_attempts + 1))
      resize_failures=$((resize_failures + 1))
    }
    printf 'liveness mutation %s\n' "$cycle" >"$PRIMARY_PROJECT/.gate-c-liveness-mutation"
    filesystem_mutations=$((filesystem_mutations + 1))
    run_palette_command "Refresh Git" && palette_actions=$((palette_actions + 1)) || palette_failures=$((palette_failures + 1))
  fi
  if (( elapsed >= 50 )) && [[ "$project_switch_checked" == false ]]; then
    project_switch_checked=true
    open_project "gate-c-liveness-secondary" && project_switches=$((project_switches + 1)) || project_switch_failures=$((project_switch_failures + 1))
    open_project "final-ux-stabilization-gate-c" && project_switches=$((project_switches + 1)) || project_switch_failures=$((project_switch_failures + 1))
  fi
  if (( elapsed >= 75 )) && [[ "$second_terminal_checked" == false ]]; then
    second_terminal_checked=true
    run_palette_command "New Terminal" && palette_actions=$((palette_actions + 1)) || palette_failures=$((palette_failures + 1))
    type_terminal_probe "$cycle" && terminal_probes=$((terminal_probes + 1)) || true
  fi
  if (( elapsed >= 95 )) && [[ "$resume_checked" == false ]]; then
    resume_checked=true
    kill -STOP "$APP_PID"
    sleep 1
    kill -CONT "$APP_PID"
    suspend_cycles=$((suspend_cycles + 1))
    resize_window 1728 1117 && resize_attempts=$((resize_attempts + 1)) || {
      resize_attempts=$((resize_attempts + 1))
      resize_failures=$((resize_failures + 1))
    }
  fi

  sleep "$SAMPLE_INTERVAL_SECONDS"
done

end_utc="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
actual_duration=$(( $(date +%s) - start_epoch ))
panic_signals="$(rg -i -c 'panicked at|fatal error|segmentation fault' "$APP_LOG" 2>/dev/null || true)"
refresh_storm_signals="$(rg -i -c 'refresh storm|retry storm|wake storm' "$APP_LOG" 2>/dev/null || true)"
panic_signals="${panic_signals:-0}"
refresh_storm_signals="${refresh_storm_signals:-0}"

jq -Rn '
  [inputs | split("\t") | {
    elapsed_seconds: (.[0] | tonumber),
    rss_kib: (.[1] | tonumber),
    cpu_percent: (.[2] | tonumber),
    thread_count: (.[3] | tonumber),
    fd_count: (.[4] | tonumber),
    child_process_count: (.[5] | tonumber),
    git_change_count: (.[6] | tonumber)
  }]
' <"$SAMPLES_TSV" >"$SAMPLES_JSON"

jq -n \
  --arg started_at "$start_utc" \
  --arg completed_at "$end_utc" \
  --argjson requested_duration_seconds "$DURATION_SECONDS" \
  --argjson actual_duration_seconds "$actual_duration" \
  --argjson resize_attempts "$resize_attempts" \
  --argjson resize_failures "$resize_failures" \
  --argjson palette_actions "$palette_actions" \
  --argjson palette_failures "$palette_failures" \
  --argjson project_switches "$project_switches" \
  --argjson project_switch_failures "$project_switch_failures" \
  --argjson terminal_probes "$terminal_probes" \
  --argjson suspend_resume_cycles "$suspend_cycles" \
  --argjson filesystem_mutations "$filesystem_mutations" \
  --argjson panic_signals "$panic_signals" \
  --argjson refresh_storm_signals "$refresh_storm_signals" \
  --slurpfile samples "$SAMPLES_JSON" \
  '{
    schema_version: 1,
    fixture: "final-ux-stabilization-gate-c",
    check: "signed-app-liveness-smoke",
    production_path: true,
    signed_candidate: true,
    started_at: $started_at,
    completed_at: $completed_at,
    requested_duration_seconds: $requested_duration_seconds,
    actual_duration_seconds: $actual_duration_seconds,
    privacy: {
      transcript_contents_recorded: false,
      credentials_recorded: false,
      file_paths_recorded: false
    },
    exercised: {
      project_switches: $project_switches,
      command_palette_actions: $palette_actions,
      terminal_output_probes: $terminal_probes,
      filesystem_git_mutations: $filesystem_mutations,
      resize_attempts: $resize_attempts,
      process_suspend_resume_cycles: $suspend_resume_cycles,
      os_sleep_wake_simulated: false
    },
    failures: {
      project_switch_failures: $project_switch_failures,
      palette_failures: $palette_failures,
      resize_failures: $resize_failures,
      panic_signals: $panic_signals,
      refresh_storm_signals: $refresh_storm_signals
    },
    samples: $samples[0]
  }
' >"$REPORT_PATH"

if (( resize_failures > 0 || palette_failures > 0 || project_switch_failures > 0 || panic_signals > 0 || refresh_storm_signals > 0 )); then
  echo "Gate C liveness smoke completed with failures recorded at $REPORT_PATH" >&2
  exit 1
fi

echo "Gate C liveness smoke passed: $REPORT_PATH"
