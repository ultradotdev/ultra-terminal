#!/usr/bin/env bash
# Basic launch/restore smoke in a disposable macOS guest. No Accessibility grants.
set -euo pipefail
base="${1:?Usage: smoke_tart_macos.sh BASE_VM SIGNED_DMG}"
dmg="${2:?Provide the notarized DMG}"
[[ -f "$dmg" ]] || exit 1
export TART_NO_AUTO_PRUNE=1
share="$(mktemp -d "${TMPDIR:-/tmp}/ultra-smoke.XXXXXXXX")"
vm="ultra-guest-${share##*.}"
cloned=0
pid=""
cleanup() {
  if [[ -n "$pid" ]]; then
    tart stop "$vm" --timeout 15 || true
    wait "$pid" || true
  fi
  if [[ "$cloned" == 1 ]]; then
    tart delete "$vm" || echo "Clean up the test clone $vm manually." >&2
  fi
  rm -rf "$share"
}
trap cleanup EXIT
cp "$dmg" "$share/installer.dmg"
(cd "$share" && shasum -a 256 installer.dmg > SHA256SUMS)
tart clone "$base" "$vm"
cloned=1
tart run "$vm" --no-graphics --no-clipboard --no-audio --dir="UltraTest:$share:ro" &
pid=$!
for _ in {1..60}; do
  kill -0 "$pid" || exit 1
  if tart exec "$vm" /bin/test -f '/Volumes/My Shared Files/UltraTest/SHA256SUMS' 2>/dev/null; then
    break
  fi
  sleep 2
done
tart exec -i "$vm" /bin/bash -s <<'GUEST'
set -euo pipefail
cd '/Volumes/My Shared Files/UltraTest'
shasum -a 256 -c SHA256SUMS
[[ "$(stat -f %Su /dev/console)" == "$(id -un)" ]] || { echo 'A logged-in guest desktop is required.'; exit 1; }
sw_vers -productVersion
spctl --assess --type open --context context:primary-signature --verbose=2 installer.dmg
dir="$(mktemp -d /private/tmp/ultra-smoke.XXXXXXXX)"
mkdir "$dir/mount" "$dir/config" "$dir/project"
hdiutil attach -quiet -readonly -nobrowse -mountpoint "$dir/mount" installer.dmg
app="$dir/Ultra Terminal.app"
ditto "$dir/mount/Ultra Terminal.app" "$app"
hdiutil detach -quiet "$dir/mount"
codesign --verify --strict --deep -R='anchor apple generic and identifier "dev.ultra.terminal" and certificate leaf[subject.OU] = "WN53UUCY94"' "$app"
spctl --assess --type execute --verbose=2 "$app"
cd "$dir"
export ULTRA_TERMINAL_CONFIG_HOME="$dir/config" ULTRA_ICED_WINDOW_WIDTH=1200 ULTRA_ICED_WINDOW_HEIGHT=740
launch() {
  local phase="$1"
  shift
  ULTRA_ICED_CAPTURE_PATH="$dir/$phase.png" "$app/Contents/MacOS/Ultra Terminal" "$@" >"$phase.log" 2>&1 &
  local child=$!
  for _ in {1..60}; do
    if ! kill -0 "$child" 2>/dev/null; then
      wait "$child"
      test -s "$phase.png"
      grep -Fq "$dir/project" config/workspace.json
      return
    fi
    sleep 1
  done
  kill "$child" || true
  echo "$phase timed out" >&2
  exit 1
}
launch initial --project "$dir/project"
launch restore
grep -Fq 'state: ExistingStable' restore.log
echo 'Guest signature, Gatekeeper, first launch and workspace restoration passed.'
GUEST
