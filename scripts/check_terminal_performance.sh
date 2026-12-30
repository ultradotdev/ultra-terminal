#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ARTIFACT_DIR="${1:-$ROOT/artifacts/ui-delivery/logs/performance}"
MODE="${2:-all}"
REPORT="$ARTIFACT_DIR/terminal-performance.json"

mkdir -p "$ARTIFACT_DIR"

if [[ "$MODE" != "--trace-only" ]]; then
  cargo test --manifest-path "$ROOT/crates/ultra-terminal-core/Cargo.toml" \
    output_wake_gate_allows_only_one_pending_wake
  cargo test --manifest-path "$ROOT/crates/ultra-terminal-core/Cargo.toml" \
    shared_snapshots_are_reused_until_generation_changes
  cargo test --manifest-path "$ROOT/crates/ultra-terminal-core/Cargo.toml" \
    interaction_policy_does_not_build_a_cell_snapshot
  cargo test --manifest-path "$ROOT/crates/ultra-terminal-core/Cargo.toml" \
    terminal_environment_advertises_color_without_inheriting_no_color
  cargo test --manifest-path "$ROOT/crates/ultra-terminal-iced/Cargo.toml" \
    scene_cache_is_generation_and_visual_key_driven
  cargo test --manifest-path "$ROOT/crates/ultra-terminal-iced/Cargo.toml" \
    terminal_motion
fi

cargo run --release \
  --manifest-path "$ROOT/crates/ultra-terminal-iced/Cargo.toml" \
  --bin terminal-performance-trace > "$REPORT"

echo "Terminal performance trace: $REPORT"
