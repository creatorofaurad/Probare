#!/usr/bin/env bash
# Run from anywhere inside the repo:  bash preflight.sh
# Prints OK / MISSING / WARN for everything the autonomous run needs. Launch the agent only on READY.
ok=1
chk()  { name=$1; shift; if "$@" >/dev/null 2>&1; then echo "OK      $name"; else echo "MISSING $name"; ok=0; fi; }
warn() { name=$1; shift; if "$@" >/dev/null 2>&1; then echo "OK      $name"; else echo "WARN    $name"; fi; }

cd "$(git rev-parse --show-toplevel)" || { echo "not inside a git repo"; exit 1; }
echo "repo:   $(pwd)"
echo "branch: $(git rev-parse --abbrev-ref HEAD)"
echo

P=docs/specs/probare_gemini_playbook.md
T=docs/specs/T3_mutation_gate_spec.md

chk "playbook present"                       test -s "$P"
chk "playbook has Part C (TASK T8b)"         grep -q 'TASK T8b' "$P"
chk "T3 spec present"                        test -s "$T"
chk "T3 spec is the final version"           bash -c 'grep -q "DECISION (from the code audit" "$1" && grep -q "223_invariant_initiation_false_no_iterations" "$1"' _ "$T"
chk "scripts/guard.sh present + executable"  test -x scripts/guard.sh
chk "specs + guard are committed"            git ls-files --error-unmatch "$P" "$T" scripts/guard.sh
chk "working tree clean (commit WIP first)"  bash -c 'test -z "$(git status --porcelain | grep -v -E "STOP")"'
chk "tag t2-accepted exists"                 git rev-parse -q --verify refs/tags/t2-accepted
chk "cargo"                                  cargo --version
chk "z3"                                     z3 --version
chk "cvc5"                                   cvc5 --version
warn "clang (T5, T8b, T9, T11, T15 need it)" clang --version
warn "opt   (T5 needs it)"                   opt --version
warn "STOP_AFTER_T4 present (run pauses after T4)" test -e STOP_AFTER_T4
warn "no STOP file (run would halt at once)" bash -c 'test ! -e STOP'

echo
echo "toolchain: $(cargo --version 2>/dev/null) | $(rustc --version 2>/dev/null)"
echo
echo "Protected file check (manifest.rs vs tag t2-accepted). Empty output = unchanged."
echo "If it differs, the ONLY acceptable change is a mutant!(...) wrapper for mutant M62; anything else is a problem."
git diff --stat t2-accepted -- crates/probare-driver/src/manifest.rs
echo
if [ "$ok" -eq 1 ]; then
  echo "READY: now run  cd $(pwd) && hermes   (fresh session) and paste Part 2 of PROBARE_AUTONOMOUS_RUN.md"
else
  echo "NOT READY: fix every MISSING line above first."
  exit 1
fi
