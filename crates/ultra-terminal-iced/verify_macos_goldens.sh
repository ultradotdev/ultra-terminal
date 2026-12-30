#!/usr/bin/env bash
set -euo pipefail

CRATE_ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$CRATE_ROOT/../.." && pwd)"
BASELINE_DIR="${ULTRA_ICED_GOLDEN_BASELINE_DIR:-$ROOT/artifacts/ux-refresh/iced-captures}"
MAX_CHANGED_PIXELS="${ULTRA_ICED_GOLDEN_MAX_CHANGED_PIXELS:-128}"
DIFF_BIN="$CRATE_ROOT/target/debug/ui-golden-diff"
actual_dir="$(mktemp -d /private/tmp/ultra-iced-golden-verify.XXXXXX)"
preserve_actual=0

cleanup() {
  if [[ "$preserve_actual" -eq 0 ]]; then
    rm -rf "$actual_dir"
  fi
}
trap cleanup EXIT

if [[ ! -d "$BASELINE_DIR" ]]; then
  echo "Missing Iced golden baseline directory: $BASELINE_DIR" >&2
  exit 1
fi

ULTRA_TERMINAL_GOLDEN_DIR="$actual_dir" "$CRATE_ROOT/capture_macos_goldens.sh"
cargo build --quiet --manifest-path "$CRATE_ROOT/Cargo.toml" --bin ui-golden-diff

shopt -s nullglob
baselines=("$BASELINE_DIR"/*.png)
actuals=("$actual_dir"/*.png)
if [[ "${#baselines[@]}" -eq 0 ]]; then
  echo "No Iced golden baselines found in $BASELINE_DIR" >&2
  exit 1
fi
if [[ "${#baselines[@]}" -ne "${#actuals[@]}" ]]; then
  echo "Iced golden count changed: ${#baselines[@]} baselines, ${#actuals[@]} captures" >&2
  exit 1
fi

failures=0
for baseline in "${baselines[@]}"; do
  name="$(basename "$baseline")"
  actual="$actual_dir/$name"
  if [[ ! -f "$actual" ]]; then
    echo "Missing Iced capture: $name" >&2
    failures=$((failures + 1))
  elif ! comparison="$("$DIFF_BIN" "$baseline" "$actual" "$MAX_CHANGED_PIXELS" 2>&1)"; then
    echo "Iced golden changed: $name ($comparison)" >&2
    failures=$((failures + 1))
  else
    echo "$name: $comparison"
  fi
done

if [[ "$failures" -ne 0 ]]; then
  preserve_actual=1
  echo "$failures Iced golden comparison(s) failed." >&2
  echo "Actual captures preserved at $actual_dir" >&2
  exit 1
fi

echo "All ${#baselines[@]} packaged Iced goldens match."
