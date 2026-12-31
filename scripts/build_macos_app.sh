#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
METADATA="$(cargo metadata --manifest-path "$ROOT/Cargo.toml" --no-deps --format-version 1)"
IFS=$'\t' read -r APP_NAME APP_ID VERSION MINIMUM_MACOS TARGET ARCHITECTURE < <(
  /usr/bin/python3 "$ROOT/scripts/read_product_metadata.py" <<<"$METADATA"
)

OUTPUT_DIR="$ROOT/dist"
BIN_SRC="${CARGO_TARGET_DIR:-$ROOT/target}/$TARGET/release/ultra-terminal-iced"
ICON_SRC="$ROOT/assets/ultra-terminal-icon.icns"
ENTITLEMENTS="$ROOT/assets/UltraTerminal.entitlements"
BUILD_NUMBER="${BUILD_NUMBER:-$(date -u +%Y%m%d%H%M%S)}"
TEAM_ID="WN53UUCY94"
DEVELOPER_ID="Developer ID Application: Zorz LLC ($TEAM_ID)"
CODESIGN_IDENTITY="${CODESIGN_IDENTITY:-$DEVELOPER_ID}"
CLEAN_BUILD=0
BUILD_DMG=1
REVIEW=0
OFFICIAL=0

if [ "${NOTARIZE:-0}" = "1" ]; then
  echo "ERROR: Local review builds do not support notarization or stapling. See RELEASING.md."
  exit 1
fi

for argument in "$@"; do
  case "$argument" in
    --official) OFFICIAL=1 ;;
    --clean|-c) CLEAN_BUILD=1 ;;
    --app-only) BUILD_DMG=0 ;;
    --review) REVIEW=1; BUILD_DMG=0; OUTPUT_DIR="${ULTRA_REVIEW_DIR:-$ROOT/dist/review}" ;;
    *) echo "Unknown argument: $argument"; exit 1 ;;
  esac
done

if [[ "$OFFICIAL" == 1 ]]; then
  FEATURES=("--features=ultra-themes")
  [[ -f "$ICON_SRC" ]] || { echo "Official branding assets are required." >&2; exit 1; }
else
  FEATURES=("--no-default-features")
  IFS=$'\t' read -r APP_NAME APP_ID VERSION MINIMUM_MACOS TARGET ARCHITECTURE < <(
    /usr/bin/python3 "$ROOT/scripts/read_product_metadata.py" --source <<<"$METADATA"
  )
  BUILD_DMG=0
  OUTPUT_DIR="$ROOT/dist/source"
  CODESIGN_IDENTITY=-
fi
REPORT="$OUTPUT_DIR/release-package-report.json"

if [ "$TARGET" != "aarch64-apple-darwin" ] || [ "$ARCHITECTURE" != "arm64" ]; then
  echo "ERROR: Cargo product metadata must target Apple Silicon arm64."
  exit 1
fi

cd "$ROOT"
unset ULTRA_SPARKLE_SDK
if [[ "$OFFICIAL" = 1 && ( -n "${UPDATE_FEED_URL:-}" || -n "${UPDATE_PUBLIC_KEY:-}" ) ]]; then
  : "${UPDATE_FEED_URL:?Set the HTTPS appcast URL}"
  : "${UPDATE_PUBLIC_KEY:?Set the Sparkle public key}"
  ULTRA_SPARKLE_SDK="$(scripts/sparkle/sdk.sh)"
  export ULTRA_SPARKLE_SDK
fi
if [ "$CLEAN_BUILD" = "1" ]; then
  cargo clean -p ultra-terminal-iced --release --target "$TARGET"
fi

MACOSX_DEPLOYMENT_TARGET="$MINIMUM_MACOS" \
  cargo build --locked "${FEATURES[@]}" --release --target "$TARGET" -p ultra-terminal-iced

if [ ! -x "$BIN_SRC" ]; then
  echo "ERROR: Expected release executable was not produced at $BIN_SRC"
  exit 1
fi

# Keep the last verified package intact if key access or timestamping fails.
mkdir -p "$OUTPUT_DIR"
STAGE="$(mktemp -d "$OUTPUT_DIR/.package.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
APP_DIR="$STAGE/$APP_NAME.app"
BIN_DST="$APP_DIR/Contents/MacOS/$APP_NAME"
ICON_DST="$APP_DIR/Contents/Resources/UltraTerminal.icns"
PLIST="$APP_DIR/Contents/Info.plist"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
cp "$BIN_SRC" "$BIN_DST"
chmod +x "$BIN_DST"
if [[ "$OFFICIAL" == 1 ]]; then
  cp "$ICON_SRC" "$ICON_DST"
fi
cp "$ROOT/docs/Theme-Notices.md" "$ROOT/docs/Ultra-Theme-License.md" \
  "$ROOT/LICENSE" "$ROOT/NOTICE" "$ROOT/BRANDING.md" "$APP_DIR/Contents/Resources/"

cat > "$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>$APP_NAME</string>
  <key>CFBundleExecutable</key>
  <string>$APP_NAME</string>
  <key>CFBundleIdentifier</key>
  <string>$APP_ID</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>$APP_NAME</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$VERSION</string>
  <key>CFBundleVersion</key>
  <string>$BUILD_NUMBER</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key>
  <string>$MINIMUM_MACOS</string>
  <key>LSArchitecturePriority</key>
  <array><string>arm64</string></array>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSCameraUsageDescription</key>
  <string>$APP_NAME allows Preview websites to request camera access through the standard macOS permission prompt.</string>
  <key>NSMicrophoneUsageDescription</key>
  <string>$APP_NAME allows Preview websites to request microphone access through the standard macOS permission prompt.</string>
</dict>
</plist>
EOF

if [[ "$OFFICIAL" == 1 ]]; then
  /usr/libexec/PlistBuddy -c "Add :CFBundleIconFile string UltraTerminal" "$PLIST"
fi

SIGNING_TYPE="identity"
SIGN_ARGS=(--force --options runtime --sign "$CODESIGN_IDENTITY" --entitlements "$ENTITLEMENTS")
case "$CODESIGN_IDENTITY" in
  "Developer ID Application:"*) SIGN_ARGS+=(--timestamp); SIGNING_TYPE="developer-id" ;;
  -) SIGNING_TYPE="ad-hoc" ;;
esac
if [[ -n "${ULTRA_SPARKLE_SDK:-}" ]]; then
  source scripts/sparkle/embed.sh
fi
echo "Signing $APP_NAME with $CODESIGN_IDENTITY"
codesign "${SIGN_ARGS[@]}" "$APP_DIR"
codesign --verify --deep --strict --verbose=2 "$APP_DIR"

ACTUAL_ARCHITECTURES="$(lipo -archs "$BIN_DST")"
if [ "$ACTUAL_ARCHITECTURES" != "arm64" ]; then
  echo "ERROR: Expected an arm64-only executable, found: $ACTUAL_ARCHITECTURES"
  exit 1
fi

SIGNING_SUMMARY="$(codesign -dvv "$APP_DIR" 2>&1)"
if [ "$CODESIGN_IDENTITY" = "$DEVELOPER_ID" ]; then
  codesign --verify --strict -R="anchor apple generic and identifier \"$APP_ID\" and certificate leaf[subject.OU] = \"$TEAM_ID\" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists" "$APP_DIR"
  grep -Fxq "Authority=$DEVELOPER_ID" <<<"$SIGNING_SUMMARY" &&
    grep -q '^Timestamp=' <<<"$SIGNING_SUMMARY" || {
      echo "ERROR: Expected a timestamped $DEVELOPER_ID signature." >&2
      exit 1
    }
fi
ENTITLEMENTS_XML="$(codesign -d --entitlements :- "$APP_DIR" 2>/dev/null || true)"
EXECUTABLE_SHA256="$(shasum -a 256 "$BIN_DST" | awk '{print $1}')"

APP_NAME="$APP_NAME" APP_ID="$APP_ID" VERSION="$VERSION" BUILD_NUMBER="$BUILD_NUMBER" \
MINIMUM_MACOS="$MINIMUM_MACOS" TARGET="$TARGET" SIGNING_TYPE="$SIGNING_TYPE" \
CODESIGN_IDENTITY="$CODESIGN_IDENTITY" SIGNING_SUMMARY="$SIGNING_SUMMARY" \
ENTITLEMENTS_XML="$ENTITLEMENTS_XML" EXECUTABLE_SHA256="$EXECUTABLE_SHA256" \
/usr/bin/python3 - "$STAGE/release-package-report.json" <<'PY'
import json
import os
import pathlib
import sys

path = pathlib.Path(sys.argv[1])
path.write_text(json.dumps({
    "schema_version": 1,
    "product": os.environ["APP_NAME"],
    "bundle_identifier": os.environ["APP_ID"],
    "version": os.environ["VERSION"],
    "build_number": os.environ["BUILD_NUMBER"],
    "minimum_macos": os.environ["MINIMUM_MACOS"],
    "target": os.environ["TARGET"],
    "architectures": ["arm64"],
    "application": str(path.parent.parent / f'{os.environ["APP_NAME"]}.app'),
    "signing": {
        "type": os.environ["SIGNING_TYPE"],
        "identity_requested": os.environ["CODESIGN_IDENTITY"],
        "hardened_runtime": True,
        "verified": True,
        "summary": os.environ["SIGNING_SUMMARY"].replace(
            f"Executable={path.parent}/", f"Executable={path.parent.parent}/", 1
        ),
        "entitlements": os.environ["ENTITLEMENTS_XML"],
    },
    "notarized": False,
    "stapled": False,
    "executable_sha256": os.environ["EXECUTABLE_SHA256"],
}, indent=2) + "\n")
PY

APP_DIR="$OUTPUT_DIR/$APP_NAME.app"
rm -rf "$APP_DIR"
mv "$STAGE/$APP_NAME.app" "$APP_DIR"
mv "$STAGE/release-package-report.json" "$REPORT"

echo "Built and signed $APP_DIR (v$VERSION build $BUILD_NUMBER, $ARCHITECTURE, $SIGNING_TYPE)"
echo "Package report: $REPORT"

if [ "$BUILD_DMG" = "1" ]; then
  SKIP_BUILD=1 "$ROOT/scripts/create_dmg.sh"
fi
