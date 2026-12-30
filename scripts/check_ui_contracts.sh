#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"

echo "Delegating to the active Iced UI contracts."
exec "$ROOT/scripts/check_iced_ui_contracts.sh" "$@"
