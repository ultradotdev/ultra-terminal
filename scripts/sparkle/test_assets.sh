#!/bin/bash
# Turn the isolated loopback review build into an older seed and an unchanged update.
set -euo pipefail
lab="${1:?supply the rehearsal directory}"
sdk="${2:?supply the pinned SDK path}"
app="Ultra Terminal.app"
mkdir -p "$lab/public" "$lab/seed"
ditto "$lab/review/$app" "$lab/seed/$app"
plist="$lab/seed/$app/Contents/Info.plist"
test "$(plutil -extract SUFeedURL raw "$plist")" = http://127.0.0.1:18752/appcast.xml
test "$(plutil -extract CFBundleVersion raw "$plist")" = 20261231050101
version=$(plutil -extract CFBundleShortVersionString raw "$plist")
plutil -replace CFBundleVersion -string 20261231050100 "$plist"
codesign --force --options runtime --sign "${CODESIGN_IDENTITY:--}" --entitlements assets/UltraTerminal.entitlements "$lab/seed/$app"
codesign --verify --deep --strict "$lab/seed/$app"
ditto -c -k --keepParent "$lab/seed/$app" "$lab/public/seed.zip"
mkdir -p "$lab/dmg"; ditto "$lab/review/$app" "$lab/dmg/$app"
hdiutil create -quiet -ov -fs APFS -format UDZO -srcfolder "$lab/dmg" "$lab/public/update.dmg"
python3 scripts/sparkle/appcast.py "$lab/public/update.dmg" http://127.0.0.1:18752/update.dmg 20261231050101 "$version" \
    --sdk "$sdk" --output "$lab/public/appcast.xml" --test-key "$lab/test.key"
