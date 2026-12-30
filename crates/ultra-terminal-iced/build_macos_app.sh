#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"

echo "Delegating to the canonical Ultra Terminal packager at scripts/build_macos_app.sh"
exec "$ROOT/scripts/build_macos_app.sh" "$@"
