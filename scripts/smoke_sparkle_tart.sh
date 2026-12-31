#!/bin/bash
# No public endpoint, Apple credentials, host Accessibility or real update keys.
set -euo pipefail
cd "$(dirname "$0")/.."
base="${1:?Usage: scripts/smoke_sparkle_tart.sh BASE_VM}"
export TART_NO_AUTO_PRUNE=1
lab=$(mktemp -d "${TMPDIR:-/tmp}/ultra-update.XXXXXXXX")
vm="ultra-update-${lab##*.}"
pid=""
cloned=0
cleanup() {
    if [[ -n "$pid" ]]; then
        tart stop "$vm" --timeout 15 || true
        wait "$pid" || true
    fi
    if [[ "$cloned" == 1 ]]; then
        tart delete "$vm" || echo "Clean up the test clone $vm manually." >&2
    fi
    rm -rf "$lab"
}
trap cleanup EXIT
(umask 077; swift scripts/sparkle/test_key.swift "$lab/test.key" >"$lab/test.pub")
export UPDATE_FEED_URL=http://127.0.0.1:18752/appcast.xml
UPDATE_PUBLIC_KEY=$(cat "$lab/test.pub")
export UPDATE_PUBLIC_KEY
export CODESIGN_IDENTITY="${SPARKLE_TEST_IDENTITY:--}"
ULTRA_REVIEW_DIR="$lab/review" BUILD_NUMBER=20261231050101 \
    scripts/build_macos_app.sh --official --review
scripts/sparkle/test_assets.sh "$lab" "$(scripts/sparkle/sdk.sh)"
tart clone "$base" "$vm"
cloned=1
tart run "$vm" --no-graphics --no-clipboard --no-audio --dir="UpdateTest:$lab/public:ro" &
pid=$!
for _ in {1..60}; do
    kill -0 "$pid"
    if tart exec "$vm" /bin/test -f '/Volumes/My Shared Files/UpdateTest/seed.zip' 2>/dev/null; then break; fi
    sleep 2
done
tart exec -i "$vm" /bin/bash -s <scripts/sparkle/guest.sh
