#!/bin/bash
# Sourced by build_macos_app.sh before the outer bundle is signed.
set -euo pipefail
fw="$APP_DIR/Contents/Frameworks/Sparkle.framework"
mkdir -p "$fw"
# Non-sandboxed apps don't need the optional XPC services.
rsync -a --exclude=XPCServices "$ULTRA_SPARKLE_SDK/Sparkle.framework/" "$fw/"
cp "$ULTRA_SPARKLE_SDK/LICENSE" "$APP_DIR/Contents/Resources/Sparkle-LICENSE"
nested=(--force --sign "$CODESIGN_IDENTITY" --options runtime)
if [[ "$SIGNING_TYPE" = developer-id ]]; then nested+=(--timestamp); fi
for part in "$fw/Versions/B/Autoupdate" "$fw/Versions/B/Updater.app" "$fw"; do
    codesign "${nested[@]}" "$part"
done
/usr/bin/python3 - "$PLIST" "$UPDATE_FEED_URL" "$UPDATE_PUBLIC_KEY" "$REVIEW" <<'PY'
import base64, plistlib, sys, urllib.parse
from pathlib import Path
path, url, key, review = sys.argv[1:]
parsed = urllib.parse.urlsplit(url)
test = review == '1' and url == 'http://127.0.0.1:18752/appcast.xml'
if not (test or parsed.scheme == 'https') or not parsed.hostname or parsed.username is not None or parsed.query or parsed.fragment:
    raise SystemExit('Use an HTTPS feed without embedded credentials.')
if len(base64.b64decode(key, validate=True)) != 32:
    raise SystemExit('Expected a Sparkle Ed25519 public key')
info = plistlib.loads(Path(path).read_bytes())
info.update(SUFeedURL=url, SUPublicEDKey=key, SURequireSignedFeed=True,
            SUVerifyUpdateBeforeExtraction=True, SURequireFeedBundleIdentifier=True,
            SUScheduledCheckInterval=86400, SUSendProfileInfo=False)
Path(path).write_bytes(plistlib.dumps(info))
PY
