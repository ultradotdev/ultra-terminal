#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
METADATA="$(cargo metadata --manifest-path "$ROOT/Cargo.toml" --no-deps --format-version 1)"
IFS=$'\t' read -r APP_NAME APP_ID VERSION MINIMUM_MACOS TARGET ARCHITECTURE < <(
  /usr/bin/python3 "$ROOT/scripts/read_product_metadata.py" <<<"$METADATA"
)
APP="$ROOT/dist/$APP_NAME.app"
EXECUTABLE="$APP/Contents/MacOS/$APP_NAME"
PLIST="$APP/Contents/Info.plist"
DMG="$ROOT/dist/$APP_NAME-$VERSION-$ARCHITECTURE.dmg"
REPORT="$ROOT/dist/release-package-report.json"
SOURCE_ONLY=0
PRODUCTION=0

for argument in "$@"; do
  case "$argument" in
    --production) PRODUCTION=1 ;;
    --source-only) SOURCE_ONLY=1 ;;
    *) echo "Unknown argument: $argument" >&2; exit 1 ;;
  esac
done

APP_NAME="$APP_NAME" APP_ID="$APP_ID" VERSION="$VERSION" \
MINIMUM_MACOS="$MINIMUM_MACOS" TARGET="$TARGET" ARCHITECTURE="$ARCHITECTURE" \
/usr/bin/python3 - "$ROOT" "$METADATA" <<'PY'
import json
import os
import pathlib
import plistlib
import re
import sys

root = pathlib.Path(sys.argv[1])
expected = {
    "com.apple.security.device.camera": True,
    "com.apple.security.device.microphone": True,
}
assert plistlib.loads((root / "assets/UltraTerminal.entitlements").read_bytes()) == expected
metadata = json.loads(sys.argv[2])
product = next(pkg for pkg in metadata["packages"] if pkg["name"] == "ultra-terminal-iced")["metadata"]["ultra-terminal"]
assert product["source-name"] == "Terminal Workspace"
assert product["source-identifier"] == "org.community.terminalworkspace"
assert os.environ["APP_NAME"] == "Ultra Terminal"
assert os.environ["APP_ID"] == "dev.ultra.terminal"
version = os.environ["VERSION"]
assert re.fullmatch(r"\d+\.\d+\.\d+", version)
assert f"## [{version}]" in (root / "CHANGELOG.md").read_text()
assert version in (root / "README.md").read_text()
if os.environ.get("GITHUB_REF_TYPE") == "tag":
    assert os.environ["GITHUB_REF_NAME"] in (version, "v" + version)
assert os.environ["MINIMUM_MACOS"] == "13.0"
assert os.environ["TARGET"] == "aarch64-apple-darwin"
assert os.environ["ARCHITECTURE"] == "arm64"

packages = {package["name"]: package for package in metadata["packages"]}
active = {"ultra-terminal-iced", "ultra-terminal-core", "ultra-terminal-theme"}
assert active.issubset(packages)
for name in active:
    assert packages[name]["license"] == "Apache-2.0", name
    assert packages[name]["publish"] == [], name
for document in ("LICENSE", "NOTICE", "BRANDING.md", "THIRD_PARTY_NOTICES.md", "SECURITY.md", "CONTRIBUTING.md"):
    assert (root / document).read_text().strip(), document
assert all(packages[name]["version"] == os.environ["VERSION"] for name in active)
notices = (root / "docs/Theme-Notices.md").read_text()
theme_license = (root / "docs/Ultra-Theme-License.md").read_text()
assert "Ultra-Theme-License.md" in notices
for name in ("Ultra Dusk", "Ultra Vivid", "Ultra Broadcast", "Keith Posehn", "Zorz LLC"):
    assert name in theme_license, f"Missing Ultra license term: {name}"
source = (root / "crates/ultra-terminal-theme/src/lib.rs").read_text()
names = re.findall(r'^\s*theme\(\s*"([^"]+)"', source, re.M)
assert names, "No third-party palettes found"
for name in names + ["Ultra Dusk", "Ultra Vivid", "Ultra Broadcast", "InspiredGitHub", "Base16"]:
    assert name in notices, f"Missing theme credit for {name}"
default_members = set(metadata["workspace_default_members"])
assert default_members == {packages["ultra-terminal-iced"]["id"]}
assert not any(package["name"] == "ultra-terminal-2" for package in metadata["packages"])

root_manifest = (root / "Cargo.toml").read_text()
assert 'exclude = ["legacy/egui", "spikes/iced-feasibility"]' in root_manifest
wrapper = (root / "crates/ultra-terminal-iced/build_macos_app.sh").read_text()
assert 'scripts/build_macos_app.sh' in wrapper
assert 'cargo build' not in wrapper
PY

review_docs=("$ROOT/CONTRIBUTING.md")
if [[ -f "$ROOT/ui-delivery.toml" ]]; then
  review_docs+=("$ROOT/ui-delivery.toml")
fi
if rg -n \
  --glob '!check_release_package.sh' \
  'Ultra Terminal Iced Preview|dev\.ultra\.terminal\.iced-preview|dev\.codex\.ultra-terminal' \
  "$ROOT/README.md" "$ROOT/CHANGELOG.md" "$ROOT/RELEASING.md" \
  "$ROOT/SECURITY.md" "$ROOT/THIRD_PARTY_NOTICES.md" "$ROOT/docs" \
  "$ROOT/scripts" "${review_docs[@]}"; then
  echo "Living product documentation or release automation still uses a retired identity." >&2
  exit 1
elif [[ $? -ne 1 ]]; then
  echo "Unable to check product documentation." >&2
  exit 1
fi

TREE="$(cargo tree --locked --manifest-path "$ROOT/Cargo.toml" -p ultra-terminal-iced \
    --target "$TARGET" --edges normal --offline)"
if rg -q 'zune-jpeg|tiff' <<<"$TREE"; then
  echo "Unused JPEG or TIFF codecs remain in the release dependency graph." >&2
  exit 1
fi

if [[ "$SOURCE_ONLY" = "1" ]]; then
  [[ "$PRODUCTION" == 0 ]] || exit 2
  echo "Stable product source contracts passed."
  exit 0
fi

for path in "$APP" "$EXECUTABLE" "$PLIST" "$DMG" "$REPORT"; do
  if [[ ! -e "$path" ]]; then
    echo "Missing release artifact: $path" >&2
    exit 1
  fi
done

test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleDisplayName' "$PLIST")" = "$APP_NAME"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleName' "$PLIST")" = "$APP_NAME"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$PLIST")" = "$APP_NAME"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$PLIST")" = "$APP_ID"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$PLIST")" = "$VERSION"
test "$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$PLIST")" = "$MINIMUM_MACOS"
test -n "$(/usr/libexec/PlistBuddy -c 'Print :NSCameraUsageDescription' "$PLIST")"
test -n "$(/usr/libexec/PlistBuddy -c 'Print :NSMicrophoneUsageDescription' "$PLIST")"
test "$(lipo -archs "$EXECUTABLE")" = "arm64"
check_notices() {
  local source
  for source in docs/Theme-Notices.md docs/Ultra-Theme-License.md LICENSE NOTICE BRANDING.md; do
    cmp "$ROOT/$source" "$1/Contents/Resources/${source##*/}"
  done
}
check_notices "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

/usr/bin/python3 - "$REPORT" "$APP" "$DMG" "$PRODUCTION" "$VERSION" <<'PY'
import hashlib
import json
import pathlib
import plistlib
import subprocess
import sys

report = json.loads(pathlib.Path(sys.argv[1]).read_text())
assert report["product"] == "Ultra Terminal"
assert report["bundle_identifier"] == "dev.ultra.terminal"
assert report["version"] == sys.argv[5]
assert report["minimum_macos"] == "13.0"
assert report["target"] == "aarch64-apple-darwin"
assert report["architectures"] == ["arm64"]
assert pathlib.Path(report["application"]) == pathlib.Path(sys.argv[2])
assert report["signing"]["verified"] is True
assert report["signing"]["hardened_runtime"] is True
expected = plistlib.loads((pathlib.Path(sys.argv[1]).resolve().parents[1] /
                           "assets/UltraTerminal.entitlements").read_bytes())
signed = subprocess.check_output(["codesign", "-d", "--entitlements", ":-", sys.argv[2]])
assert plistlib.loads(signed) == expected, "Unexpected signed entitlements"
assert plistlib.loads(report["signing"]["entitlements"].encode()) == expected
production = sys.argv[4] == "1"
if production:
    import xml.etree.ElementTree as ET
    contents = pathlib.Path(sys.argv[2]) / "Contents"
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    assert (contents / "Frameworks/Sparkle.framework/Sparkle").is_file()
    assert (contents / "Resources/Sparkle-LICENSE").is_file()
    assert all(info.get(k) is True for k in (
        "SURequireSignedFeed", "SUVerifyUpdateBeforeExtraction", "SURequireFeedBundleIdentifier"))
    releases = "https://github.com/ultradotdev/ultra-terminal/releases"
    assert info["SUFeedURL"] == f"{releases}/latest/download/appcast.xml"
    pin = pathlib.Path(sys.argv[1]).resolve().parents[1] / "scripts/sparkle/production.pub"
    assert info["SUPublicEDKey"] == pin.read_text().strip()
    feed = pathlib.Path(sys.argv[1]).parent / "appcast.xml"
    ns = {"s": "http://www.andymatuschak.org/xml-namespaces/sparkle"}
    channel = ET.parse(feed).find("channel")
    assert channel.findtext("s:bundleIdentifier", namespaces=ns) == info["CFBundleIdentifier"]
    item = channel.find("item")
    assert item.findtext("s:version", namespaces=ns) == info["CFBundleVersion"]
    assert item.findtext("s:shortVersionString", namespaces=ns) == info["CFBundleShortVersionString"]
    enclosure = item.find("enclosure")
    assert int(enclosure.attrib["length"]) == pathlib.Path(sys.argv[3]).stat().st_size
    version = report["version"]
    assert enclosure.attrib["url"] == f"{releases}/download/v{version}/Ultra-Terminal-{version}-arm64.dmg"
    assert enclosure.attrib["{" + ns["s"] + "}edSignature"]
assert report["notarized"] is production
assert report["stapled"] is production
assert pathlib.Path(report["dmg"]["path"]) == pathlib.Path(sys.argv[3])
assert report["dmg"]["applications_shortcut"] is True
assert report["dmg"]["sha256"] == hashlib.sha256(pathlib.Path(sys.argv[3]).read_bytes()).hexdigest()
assert report["dmg"]["notarized"] is production
assert report["dmg"]["stapled"] is production
PY

MOUNT_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/ultra-terminal-dmg-check.XXXXXX")"
DEVICE=""
cleanup() {
  if [[ -n "$DEVICE" ]]; then
    hdiutil detach "$DEVICE" -quiet || true
  fi
  rm -rf "$MOUNT_ROOT"
}
trap cleanup EXIT
if ! ATTACH_OUTPUT="$(hdiutil attach -readonly -nobrowse -mountpoint "$MOUNT_ROOT" "$DMG")"; then
  echo "Unable to mount release disk image: $DMG" >&2
  exit 1
fi
DEVICE="$(awk '/^\/dev\// {print $1; exit}' <<<"$ATTACH_OUTPUT")"
if [[ -z "$DEVICE" ]]; then
  echo "Mounted disk image did not report a device." >&2
  exit 1
fi
test -d "$MOUNT_ROOT/$APP_NAME.app"
check_notices "$MOUNT_ROOT/$APP_NAME.app"
test -L "$MOUNT_ROOT/Applications"
test "$(readlink "$MOUNT_ROOT/Applications")" = "/Applications"
codesign --verify --deep --strict --verbose=2 "$MOUNT_ROOT/$APP_NAME.app"

if [[ "$PRODUCTION" == 1 ]]; then
  for artifact in "$APP" "$MOUNT_ROOT/$APP_NAME.app" "$DMG"; do
    codesign --verify --strict -R='anchor apple generic and certificate leaf[subject.OU] = "WN53UUCY94" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists' "$artifact"
    xcrun stapler validate "$artifact"
  done
  spctl --assess --type execute --verbose=2 "$MOUNT_ROOT/$APP_NAME.app"
fi

cmp "$EXECUTABLE" "$MOUNT_ROOT/$APP_NAME.app/Contents/MacOS/$APP_NAME"
DMG_PYTHON="${DMG_PYTHON:-$ROOT/dist/dmg-tools/bin/python}"
"$DMG_PYTHON" "$ROOT/scripts/dmg_layout.py" check "$APP_NAME" "$MOUNT_ROOT"

echo "Stable application and DMG contracts passed."
