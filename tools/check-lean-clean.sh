#!/usr/bin/env sh
# Fails if any Lean source contains a forbidden placeholder.
set -eu
cd "$(dirname "$0")/../lean"
if grep -rnE '\b(sorry|admit)\b' --include='*.lean' .; then
  echo "FAIL: forbidden placeholder found in Lean sources" >&2
  exit 1
fi
echo "ok: no forbidden placeholders in Lean sources"
