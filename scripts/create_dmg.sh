#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
METADATA="$(cargo metadata --manifest-path "$ROOT/Cargo.toml" --no-deps --format-version 1)"
IFS=$'\t' read -r APP_NAME APP_ID VERSION MINIMUM_MACOS TARGET ARCHITECTURE < <(
  /usr/bin/python3 "$ROOT/scripts/read_product_metadata.py" <<<"$METADATA"
)
APP_BUNDLE="$ROOT/dist/$APP_NAME.app"
DMG_PATH="$ROOT/dist/$APP_NAME-$VERSION-$ARCHITECTURE.dmg"

if [ "${NOTARIZE:-0}" = "1" ]; then
  echo "ERROR: Local review builds do not support notarization or stapling. See RELEASING.md."
  exit 1
fi

if [ "${SKIP_BUILD:-0}" != "1" ]; then
  "$ROOT/scripts/build_macos_app.sh" --official --app-only
fi
if [ ! -d "$APP_BUNDLE" ]; then
  echo "ERROR: $APP_BUNDLE does not exist. Build the application first."
  exit 1
fi

DMG_PYTHON="${DMG_PYTHON:-$ROOT/dist/dmg-tools/bin/python}"
if ! "$DMG_PYTHON" -c 'import dmgbuild, ds_store' 2>/dev/null; then
  echo "Install the DMG tools as described in RELEASING.md or set DMG_PYTHON." >&2
  exit 1
fi
codesign --verify --deep --strict "$APP_BUNDLE"
STAGING_DIR="$(mktemp -d "$ROOT/dist/.dmg.XXXXXX")"
trap 'rm -rf "$STAGING_DIR"' EXIT
swift "$ROOT/scripts/dmg_background.swift" "$STAGING_DIR"
"$DMG_PYTHON" "$ROOT/scripts/dmg_layout.py" build "$APP_NAME" "$STAGING_DIR" "$APP_BUNDLE"
hdiutil verify -quiet "$STAGING_DIR/installer.dmg"
mv -f "$STAGING_DIR/installer.dmg" "$DMG_PATH"

DMG_SHA256="$(shasum -a 256 "$DMG_PATH" | awk '{print $1}')"
APP_NAME="$APP_NAME" VERSION="$VERSION" ARCHITECTURE="$ARCHITECTURE" \
DMG_SHA256="$DMG_SHA256" /usr/bin/python3 - "$ROOT/dist/release-package-report.json" <<'PY'
import json
import os
import pathlib
import sys

path = pathlib.Path(sys.argv[1])
report = json.loads(path.read_text())
filename = f'{os.environ["APP_NAME"]}-{os.environ["VERSION"]}-{os.environ["ARCHITECTURE"]}.dmg'
report["dmg"] = {
    "path": str(path.parent / filename),
    "sha256": os.environ["DMG_SHA256"],
    "applications_shortcut": True,
    "notarized": False,
    "stapled": False,
}
path.write_text(json.dumps(report, indent=2) + "\n")
PY

echo "Created $DMG_PATH"
echo "DMG SHA-256: $DMG_SHA256"
