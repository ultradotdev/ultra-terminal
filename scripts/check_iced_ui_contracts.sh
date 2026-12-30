#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

visual=0
features=("--no-default-features")
for argument in "$@"; do
  case "$argument" in
    --official) features=("--features=ultra-themes") ;;
    --visual) visual=1; features=("--features=ultra-themes") ;;
    *) echo "Unknown argument: $argument" >&2; exit 1 ;;
  esac
done

cargo run --locked "${features[@]}" --manifest-path crates/ultra-terminal-iced/Cargo.toml \
  --quiet --bin ui-contracts
cargo test --locked "${features[@]}" --manifest-path crates/ultra-terminal-iced/Cargo.toml --quiet
# Include private palette provenance only for official builds.
cargo test --locked "${features[@]}" --manifest-path crates/ultra-terminal-theme/Cargo.toml --quiet

if [[ "$visual" -eq 1 ]]; then
  if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "The packaged Iced visual gate requires macOS." >&2
    exit 1
  fi
  CODESIGN_IDENTITY=- bash scripts/build_macos_app.sh --official --app-only
  bash crates/ultra-terminal-iced/verify_macos_goldens.sh
fi
