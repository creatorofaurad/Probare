#!/usr/bin/env bash
set -euo pipefail

K=${1:-2}
OUT=corpus_evidence
mkdir -p "$OUT"

echo "=========================================================="
echo "Probare Coverage Corpus: Unbounded & Bounded Loop Audits"
echo "=========================================================="

for f in benchmarks/corpus/*/*.c; do
    [ -f "$f" ] || continue
    name=$(basename "$f" .c)
    echo "=== Auditing $name (K=$K) ==="
    ./target/release/probare audit "$f" --unwind-bound "$K" \
        --output "$OUT/$name" || echo "  [NOTICE] $name completed with counterexample/refutation"
done

echo ""
echo "=== AGGREGATE VERDICTS ==="
for m in "$OUT"/*/manifest.json; do
    [ -f "$m" ] || continue
    verdict=$(jq -r '.aggregate_verdict' "$m")
    printf "  %-30s %s\n" "$(dirname "$m" | xargs basename)" "$verdict"
done
