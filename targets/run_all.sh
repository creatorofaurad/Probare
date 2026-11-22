#!/usr/bin/env bash
set -euo pipefail

ROOT="/home/charles/Probare"

echo "================================================================================"
echo "  PROBARE FORMAL VERIFICATION CAMPAIGN — ALL 8 TARGET SUITES (DEFENSIVE AUDIT)"
echo "================================================================================"

cargo build --release --manifest-path "$ROOT/targets/castle/runner/Cargo.toml"
echo ""

"$ROOT/targets/xnu_skywalk/run.sh"
echo ""
"$ROOT/targets/linux_kernel/run.sh"
echo ""
"$ROOT/targets/msquic_core/run.sh"
echo ""
"$ROOT/targets/wsl2_vmbus/run.sh"
echo ""
"$ROOT/targets/dpdk_vhost/run.sh"
echo ""
"$ROOT/targets/zephyr_rtos/run.sh"
echo ""
"$ROOT/targets/freertos_kernel/run.sh"
echo ""
"$ROOT/targets/castle/run.sh"

echo ""
echo "================================================================================"
echo "  ALL 8 TARGET SUITES VERIFIED & SEALED (.pch v2 Ed25519 + SHA-256 VALID)"
echo "================================================================================"
