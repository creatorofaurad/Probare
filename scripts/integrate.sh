#!/usr/bin/env bash
# scripts/integrate.sh <your-tip> <gemini-tip>
#
# Builds a throwaway branch `integ/auto` from the `lane-base` tag, merges both
# lane tips, and reports the result (conflicts or a clean fast-gate run) to
# docs/progress/INTEGRATION.md. This script NEVER resolves conflicts — it only
# reports them for a human or a later session to act on.
set -uo pipefail
cd "$(git rev-parse --show-toplevel)" || exit 1

your_tip="${1:?usage: integrate.sh <your-tip> <gemini-tip>}"
gemini_tip="${2:?}"

report_tmp="$(mktemp)"

finish() { # $1 = exit code
    local code="$1"
    git merge --abort 2>/dev/null || true
    git checkout -q lane/base 2>/dev/null || git checkout -q task/T5 2>/dev/null || true
    git branch -D integ/auto 2>/dev/null || true
    mkdir -p docs/progress
    cp "$report_tmp" docs/progress/INTEGRATION.md
    rm -f "$report_tmp"
    exit "$code"
}

{
    echo "# Integration report ($(date -Iseconds))"
    echo
    echo "your tip:   $your_tip"
    echo "gemini tip: $gemini_tip"
    echo
} > "$report_tmp"

git branch -D integ/auto 2>/dev/null || true
git checkout -q -b integ/auto lane-base 2>/dev/null || {
    echo "integrate: FAIL (cannot branch from lane-base)" | tee -a "$report_tmp"
    finish 1
}

if ! git merge -q --no-edit "$your_tip" >> "$report_tmp" 2>&1; then
    echo "CONFLICT merging your tip $your_tip (not resolved)" | tee -a "$report_tmp"
    finish 1
fi

if ! git merge -q --no-edit "$gemini_tip" >> "$report_tmp" 2>&1; then
    echo "CONFLICT merging gemini tip $gemini_tip (not resolved)" | tee -a "$report_tmp"
    finish 1
fi

echo "CLEAN merge; running fast gate" | tee -a "$report_tmp"
if bash scripts/gate_fast.sh T5 >> "$report_tmp" 2>&1; then
    echo "integrate: CLEAN + fast gate OK" | tee -a "$report_tmp"
    finish 0
else
    echo "integrate: CLEAN merge but fast gate FAILED" | tee -a "$report_tmp"
    finish 1
fi
