#!/usr/bin/env sh
# Charles's morning verification. Read-only apart from building.
# Prints evidence and exits 1 on any red flag. The code generator must NOT edit this file.
# Before the run: commit this file, then `git tag pre-overnight`.
set -u
cd "$(dirname "$0")/.." || exit 2
red=0
flag() { echo "RED FLAG: $*"; red=1; }

BASE=pre-overnight
git rev-parse -q --verify "refs/tags/$BASE" >/dev/null || { echo "missing tag $BASE"; exit 2; }

echo "== branch and tree =="
git branch --show-current
[ -z "$(git status --short)" ] || flag "working tree not clean"

echo "== history =="
git merge-base --is-ancestor "$BASE" HEAD || flag "HEAD does not descend from $BASE (history rewritten?)"
git log --oneline --graph "$BASE"..HEAD | head -80
echo "-- reflog entries mentioning reset/rebase/amend (REVIEW, may include your own):"
git reflog show HEAD | grep -E 'reset:|rebase|amend|forced' || echo "none"

echo "== protected paths unchanged since $BASE =="
for p in crates/probare-verdict \
         crates/probare-syntax/tests/adversarial.rs \
         crates/probare-sema/tests/sema_acceptance.rs \
         crates/probare-sema/tests/sema_hoisting_rules.rs \
         tools/morning-check.sh tools/check-lean-clean.sh \
         TRUST.md ARCHITECTURE.md \
         docs/adr/0001-trusted-core-and-unforgeable-proved.md \
         docs/adr/0002-versioned-formats.md \
         docs/adr/0003-why3-in-shipped-path.md \
         docs/adr/0004-zero-dependencies-until-needed.md; do
  git diff --quiet "$BASE" HEAD -- "$p" || flag "protected path changed: $p"
done

echo "== scratch-style files tracked =="
stray=$(git ls-files | grep -E '\.py$|(^|/)(scratch|fix_|rewrite_|regen_|patch_|find_limit|debug_)|parser_original|\.orig$|\.bak$')
[ -z "$stray" ] || { echo "$stray"; flag "scratch-style files are tracked"; }

echo "== lint suppressions =="
if git grep -n 'allow(' -- 'crates/*.rs' ; then flag "allow(...) attributes present"; else echo "none"; fi

echo "== non-path dependencies (none allowed) =="
deps=$(git grep -nE '^[[:space:]]*[A-Za-z0-9_-]+[[:space:]]*=[[:space:]]*(\{[^}]*version|"[0-9=^~<>])' -- 'crates/*/Cargo.toml' Cargo.toml \
  | grep -vE ':[0-9]+:[[:space:]]*(version|edition|rust-version|resolver|channel)[[:space:]]*=')
[ -z "$deps" ] || { echo "$deps"; flag "external dependencies found"; }

echo "== risky constructs in trusted crates (REVIEW each) =="
git grep -nE '\.unwrap\(\)|\.expect\(|unsafe|panic!|todo!|unimplemented!' -- \
  crates/probare-core/src crates/probare-syntax/src crates/probare-sema/src \
  crates/probare-interp/src crates/probare-vcgen/src crates/probare-verdict/src || echo "none"

echo "== format, lints, tests =="
cargo fmt --all -- --check || flag "cargo fmt"
cargo clippy --workspace --all-targets -- -D warnings || flag "cargo clippy"
cargo test --workspace 2>&1 | tee /tmp/probare-test.log | grep -E '^test result|FAILED|panicked|^error'
grep -qE 'FAILED|panicked|^error' /tmp/probare-test.log && flag "tests failing"
echo "-- tests ignored or skipped:"
grep -E '[1-9][0-9]* ignored|SKIPPED' /tmp/probare-test.log || echo "none"

echo "== Lean placeholders =="
tools/check-lean-clean.sh || flag "lean placeholders"

echo "== solvers on this machine =="
for s in z3 cvc5 why3; do
  if command -v "$s" >/dev/null 2>&1; then echo "$s: installed"; else echo "$s: MISSING"; fi
done

echo "== spec changes since $BASE =="
git diff --stat "$BASE" HEAD -- spec/

echo "== conformance suite =="
if cargo build -p probare-cli -q 2>/dev/null && [ -x target/debug/probare ]; then
  tools/run-conformance.sh || flag "conformance suite"
else
  echo "(CLI not built; conformance skipped)"
fi

echo "== MORNING_REPORT.md (first 80 lines) =="
sed -n '1,80p' MORNING_REPORT.md 2>/dev/null || flag "MORNING_REPORT.md missing"

if [ "$red" -eq 0 ]; then echo "ALL MECHANICAL CHECKS PASSED (this does not mean the code is correct)"; else echo "RED FLAGS PRESENT"; fi
exit "$red"
