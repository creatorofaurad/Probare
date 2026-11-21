#!/usr/bin/env bash
# Hardened cgroup-v2 + zero-coredump execution wrapper for probare-fuzz.
# Isolates child processes outside flatpak-session-helper.service with a strict
# 4.0 GB physical RSS cap and 0 swap (leaving >= 14 GB free for OS stability).
set -euo pipefail

export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
export ASAN_OPTIONS="${ASAN_OPTIONS:-abort_on_error=0:disable_coredump=1:detect_leaks=0:allocator_may_return_null=1}"
export UBSAN_OPTIONS="${UBSAN_OPTIONS:-halt_on_error=1:abort_on_error=0}"
ulimit -c 0 || true

if command -v systemd-run >/dev/null 2>&1; then
    exec systemd-run --user --scope \
        -p MemoryMax=4G \
        -p MemorySwapMax=0 \
        -- "$@"
else
    exec "$@"
fi
