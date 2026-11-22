#!/usr/bin/env bash
set -euo pipefail

ROOT="/home/charles/Probare"
RUNNER_DIR="$ROOT/targets/castle/runner"
RUNNER_BIN="$RUNNER_DIR/target/release/castle-runner"

echo "[Target 8: Full CASTLE-C250 Benchmark] Building native Rust benchmark harness..."
cargo build --release --manifest-path "$RUNNER_DIR/Cargo.toml"

echo "[Target 8: Full CASTLE-C250 Benchmark] Evaluating Clang Static Analyzer vs. Probare across all 250 C programs..."
"$RUNNER_BIN"

echo "[Target 8: Full CASTLE-C250 Benchmark] COMPLETE — Paper table written to $ROOT/probare_out/castle_benchmark/CASTLE_PAPER_TABLE.md"
