#!/usr/bin/env bash
# scripts/run_conformance.sh — Run full Probare (.prb) and C (conformance-c/) conformance suites.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT_DIR}"

echo "[Conformance 1/2] Running Probare (.prb) conformance suite (conformance/cases/)..."
cargo test -p probare-cli --test canary_suite -- --nocapture

echo "[Conformance 2/2] Running C/LLVM conformance suite (conformance-c/cases/)..."
cargo test -p probare-llvm --test c_path_conformance -- --nocapture

echo "[Conformance] ALL CONFORMANCE SUITES PASSED."
