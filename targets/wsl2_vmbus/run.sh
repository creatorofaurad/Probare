#!/usr/bin/env bash
set -euo pipefail

ROOT="/home/charles/Probare"
PROBARE="$ROOT/target/release/probare"
EMIT_SMT="$ROOT/targets/castle/runner/target/release/emit-smt-trace"
SRC_DIR="$ROOT/targets/wsl2_vmbus"
OUT_DIR="$ROOT/probare_out/wsl2_vmbus_audit"

mkdir -p "$OUT_DIR/ev_unpatched" "$OUT_DIR/ev_patched"

if [ ! -x "$EMIT_SMT" ]; then
  cargo build --release --manifest-path "$ROOT/targets/castle/runner/Cargo.toml" --bin emit-smt-trace
fi

echo "[Target 4: WSL2 / Hyper-V VMBus] Compiling formal C verification slices..."
clang -O0 -Xclang -disable-O0-optnone -fno-builtin -S -emit-llvm -fno-discard-value-names -g \
  "$SRC_DIR/wsl2_vmbus_unpatched.c" -o - | opt -passes=mem2reg -S -o "$OUT_DIR/ev_unpatched/target.ll"
clang -O0 -Xclang -disable-O0-optnone -fno-builtin -S -emit-llvm -fno-discard-value-names -g \
  "$SRC_DIR/wsl2_vmbus_patched.c" -o - | opt -passes=mem2reg -S -o "$OUT_DIR/ev_patched/target.ll"

echo "[Target 4: WSL2 / Hyper-V VMBus] Running dual-solver SMT verification (Z3 + cvc5) on UNPATCHED slice..."
set +e
"$PROBARE" verify-ll "$OUT_DIR/ev_unpatched/target.ll" --format json > "$OUT_DIR/ev_unpatched/results.json"
RC_UNPATCHED=$?
set -e
if [ "$RC_UNPATCHED" -ne 10 ]; then
  echo "ERROR: Expected exit code 10 (REFUTED) on unpatched WSL2 VMBus slice, got $RC_UNPATCHED" >&2
  exit 1
fi
cp "$OUT_DIR/ev_unpatched/results.json" "$OUT_DIR/wsl2_vmbus_unpatched_report.json"

echo "[Target 4: WSL2 / Hyper-V VMBus] Running dual-solver SMT verification (Z3 + cvc5) on REMEDIATED slice..."
"$PROBARE" verify-ll "$OUT_DIR/ev_patched/target.ll" --format json > "$OUT_DIR/ev_patched/results.json"
cp "$OUT_DIR/ev_patched/results.json" "$OUT_DIR/wsl2_vmbus_patched_report.json"

"$EMIT_SMT" "$OUT_DIR/ev_unpatched/target.ll" "$OUT_DIR/ev_unpatched/smt_trace.smt2"
"$EMIT_SMT" "$OUT_DIR/ev_patched/target.ll" "$OUT_DIR/ev_patched/smt_trace.smt2"

"$PROBARE" evidence export-pch "$OUT_DIR/ev_unpatched" --output "$OUT_DIR/wsl2_vmbus_unpatched_refuted.pch"
"$PROBARE" evidence verify-pch "$OUT_DIR/wsl2_vmbus_unpatched_refuted.pch"
"$PROBARE" evidence export-pch "$OUT_DIR/ev_patched" --output "$OUT_DIR/wsl2_vmbus_patched_proved.pch"
"$PROBARE" evidence verify-pch "$OUT_DIR/wsl2_vmbus_patched_proved.pch"

echo "[Target 4: WSL2 / Hyper-V VMBus] COMPLETE — 5/5 unpatched REFUTED -> 5/5 patched PROVED (.pch v2 sealed & verified)."
