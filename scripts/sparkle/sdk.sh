#!/bin/bash
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
version=2.11.2
sha=5bf1bedbee125ed4de7fa2499969976ba5bd8e2a5bd0c2e3a6ad8757178ac528
dir="$root/dist/sparkle-$version"
mkdir -p "$dir"
cd "$dir"
if [[ ! -f sdk.tar.xz ]]; then
    curl -fsSL --proto '=https' "https://github.com/sparkle-project/Sparkle/releases/download/$version/Sparkle-$version.tar.xz" -o sdk.tar.xz
fi
echo "$sha  sdk.tar.xz" | shasum -a 256 -c - >&2
tar -xf sdk.tar.xz Sparkle.framework bin LICENSE
echo "$dir"
