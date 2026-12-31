#!/usr/bin/env bash
# Explicit local distribution step. Never creates a tag or publishes a release.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${NOTARY_PROFILE:?Set the local notarytool Keychain profile}"
: "${RELEASE_COMMIT:?Set the reviewed full commit SHA}"
[[ "$(git rev-parse HEAD)" == "$RELEASE_COMMIT" && -z "$(git status --porcelain)" ]] ||
  { echo 'Expected a clean checkout of the reviewed commit.' >&2; exit 1; }
[[ "$(git submodule status vendor/ultra-design-tokens)" == ' '* ]] ||
  { echo 'Initialize the pinned theme submodule.' >&2; exit 1; }
theme_commit="$(git rev-parse HEAD:vendor/ultra-design-tokens)"
grep -Fq "($theme_commit)" docs/Ultra-Theme-License.md ||
  { echo 'The Ultra Theme License does not list this theme revision.' >&2; exit 1; }
[[ ! -e dist/release-package-report.json ]] ||
  { echo 'Use a fresh checkout to preserve previous release evidence.' >&2; exit 1; }
export CODESIGN_IDENTITY='Developer ID Application: Zorz LLC (WN53UUCY94)'
scripts/check_release_package.sh --source-only
releases=https://github.com/ultradotdev/ultra-terminal/releases
export UPDATE_FEED_URL="$releases/latest/download/appcast.xml"
sdk="$(scripts/sparkle/sdk.sh)"
UPDATE_PUBLIC_KEY="$("$sdk/bin/generate_keys" --account dev.ultra.terminal -p)"
[[ "$UPDATE_PUBLIC_KEY" == "$(cat scripts/sparkle/production.pub)" ]] ||
  { echo 'Sparkle public key differs from the pinned production key. Check the signing Keychain.' >&2; exit 1; }
export UPDATE_PUBLIC_KEY
xcrun notarytool history --keychain-profile "$NOTARY_PROFILE" >/dev/null
scripts/build_macos_app.sh --official --app-only
report=dist/release-package-report.json
app='dist/Ultra Terminal.app'
version=$(/usr/bin/python3 -c 'import json; print(json.load(open("dist/release-package-report.json"))["version"])')
dmg="dist/Ultra Terminal-$version-arm64.dmg"
asset="Ultra-Terminal-$version-arm64.dmg"
UPDATE_DMG_URL="$releases/download/v$version/$asset"

submit() {
  local file="$1" receipt="$2"
  xcrun notarytool submit "$file" --keychain-profile "$NOTARY_PROFILE" \
    --wait --output-format json > "$receipt"
  /usr/bin/python3 - "$receipt" <<'PY'
import json, sys
with open(sys.argv[1]) as f:
    result = json.load(f)
print(result['id'], result['status'])
if result['status'] != 'Accepted':
    sys.exit('Notarization unsuccessful. Inspect the submission log before retrying.')
PY
}

ditto -c -k --keepParent "$app" dist/notary-app.zip
submit dist/notary-app.zip dist/notary-app.json
xcrun stapler staple "$app"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose=2 "$app"
SKIP_BUILD=1 scripts/create_dmg.sh
scripts/check_release_package.sh
codesign --force --timestamp --sign "$CODESIGN_IDENTITY" "$dmg"
codesign --verify --strict "$dmg"
submit "$dmg" dist/notary-dmg.json
xcrun stapler staple "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"

/usr/bin/python3 - "$report" "$dmg" "$RELEASE_COMMIT" <<'PY'
import hashlib, json, pathlib, sys
path, dmg = map(pathlib.Path, sys.argv[1:3])
report = json.loads(path.read_text())
report['commit'] = sys.argv[3]
for name, entry in [('app', report), ('dmg', report['dmg'])]:
    receipt = json.loads((path.parent / f'notary-{name}.json').read_text())
    entry.update(notarized=True, stapled=True, submission_id=receipt['id'])
report['dmg']['sha256'] = hashlib.sha256(dmg.read_bytes()).hexdigest()
path.write_text(json.dumps(report, indent=2) + '\n')
PY
build="$(plutil -extract CFBundleVersion raw "$app/Contents/Info.plist")"
# Stapling changes the archive. Sign only the final bytes delivered to clients.
/usr/bin/python3 scripts/sparkle/appcast.py "$dmg" "$UPDATE_DMG_URL" "$build" "$version" \
  --sdk "$sdk" --output dist/appcast.xml
scripts/check_release_package.sh --production
cd dist
shasum -a 256 "${dmg#dist/}" > SHA256SUMS
shasum -a 256 -c SHA256SUMS
# GitHub normalizes spaces in filenames. Stage the exact release asset names
# and regenerate the checksum manifest for the downloaded filenames.
mkdir -p github Casks
cp "${dmg#dist/}" "github/$asset"
cp appcast.xml github/
(cd github && shasum -a 256 "$asset" appcast.xml >SHA256SUMS && shasum -a 256 -c SHA256SUMS)
/usr/bin/python3 ../scripts/homebrew_cask.py "${dmg#dist/}" > Casks/ultra-terminal.rb
