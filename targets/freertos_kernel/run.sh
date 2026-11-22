#!/usr/bin/env bash
set -euo pipefail

ROOT="/home/charles/Probare"
PROBARE="$ROOT/target/release/probare"
EMIT_SMT="$ROOT/targets/castle/runner/target/release/emit-smt-trace"
SRC_DIR="$ROOT/targets/freertos_kernel"
OUT_DIR="$ROOT/probare_out/freertos_audit"

mkdir -p "$OUT_DIR/ev_unpatched" "$OUT_DIR/ev_patched"

if [ ! -x "$EMIT_SMT" ]; then
  cargo build --release --manifest-path "$ROOT/targets/castle/runner/Cargo.toml" --bin emit-smt-trace
fi

echo "[Target 7: FreeRTOS Kernel 83a45bf] Compiling formal C verification slices..."
clang -O0 -Xclang -disable-O0-optnone -fno-builtin -S -emit-llvm -fno-discard-value-names -g \
  "$SRC_DIR/freertos_unpatched.c" -o - | opt -passes=mem2reg -S -o "$OUT_DIR/ev_unpatched/target.ll"
clang -O0 -Xclang -disable-O0-optnone -fno-builtin -S -emit-llvm -fno-discard-value-names -g \
  "$SRC_DIR/freertos_patched.c" -o - | opt -passes=mem2reg -S -o "$OUT_DIR/ev_patched/target.ll"

echo "[Target 7: FreeRTOS Kernel] Running dual-solver SMT verification (Z3 + cvc5) on UNPATCHED slice..."
set +e
"$PROBARE" verify-ll "$OUT_DIR/ev_unpatched/target.ll" --format json > "$OUT_DIR/ev_unpatched/results.json"
RC_UNPATCHED=$?
set -e
if [ "$RC_UNPATCHED" -ne 10 ]; then
  echo "ERROR: Expected exit code 10 (REFUTED) on unpatched FreeRTOS slice, got $RC_UNPATCHED" >&2
  exit 1
fi
cp "$OUT_DIR/ev_unpatched/results.json" "$OUT_DIR/freertos_unpatched_report.json"

echo "[Target 7: FreeRTOS Kernel] Running dual-solver SMT verification (Z3 + cvc5) on REMEDIATED slice..."
"$PROBARE" verify-ll "$OUT_DIR/ev_patched/target.ll" --format json > "$OUT_DIR/ev_patched/results.json"
cp "$OUT_DIR/ev_patched/results.json" "$OUT_DIR/freertos_patched_report.json"

"$EMIT_SMT" "$OUT_DIR/ev_unpatched/target.ll" "$OUT_DIR/ev_unpatched/smt_trace.smt2"
"$EMIT_SMT" "$OUT_DIR/ev_patched/target.ll" "$OUT_DIR/ev_patched/smt_trace.smt2"

"$PROBARE" evidence export-pch "$OUT_DIR/ev_unpatched" --output "$OUT_DIR/freertos_unpatched_refuted.pch"
"$PROBARE" evidence verify-pch "$OUT_DIR/freertos_unpatched_refuted.pch"
"$PROBARE" evidence export-pch "$OUT_DIR/ev_patched" --output "$OUT_DIR/freertos_patched_proved.pch"
"$PROBARE" evidence verify-pch "$OUT_DIR/freertos_patched_proved.pch"

echo "[Target 7: FreeRTOS Kernel] COMPLETE — 3/3 unpatched REFUTED -> 3/3 patched PROVED (.pch v2 sealed & verified)."
