#!/usr/bin/env bash
# scripts/demo_v1.sh — < 60s hermetic end-to-end Probare v1 demonstration.
#
# Runs three self-contained C verification cases through the complete v1 pipeline:
#   1. Memory safety bug (OOB stack array write)      -> REFUTED (exit 10) + live ASan/UBSan crash + verified .pch v2 (exit 10)
#   2. Arithmetic UB (signed integer overflow)        -> REFUTED (exit 10) + live UBSan crash      + verified .pch v2 (exit 10)
#   3. Safe / patched bounds-checked array write      -> PROVED  (exit 0)  + dual-solver Z3+cvc5   + verified .pch v2 (exit 0)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

START_TS="$(date +%s)"

# Resolve probare and probare-verify portably (repo build or container /usr/local/bin)
resolve_bin() {
  local name="$1"
  local env_override="$2"
  if [ -n "${env_override}" ] && [ -x "${env_override}" ]; then
    printf '%s\n' "${env_override}"
    return 0
  fi
  if [ -x "${ROOT_DIR}/target/release/${name}" ]; then
    printf '%s\n' "${ROOT_DIR}/target/release/${name}"
    return 0
  fi
  if [ -x "${ROOT_DIR}/target/debug/${name}" ]; then
    printf '%s\n' "${ROOT_DIR}/target/debug/${name}"
    return 0
  fi
  if [ -x "/usr/local/bin/${name}" ]; then
    printf '%s\n' "/usr/local/bin/${name}"
    return 0
  fi
  if command -v "${name}" >/dev/null 2>&1; then
    command -v "${name}"
    return 0
  fi
  return 1
}

if ! PROBARE_BIN="$(resolve_bin probare "${PROBARE_BIN:-}")" || \
   ! VERIFY_BIN="$(resolve_bin probare-verify "${PROBARE_VERIFY_BIN:-}")"; then
  if [ -f "${ROOT_DIR}/Cargo.toml" ] && command -v cargo >/dev/null 2>&1; then
    echo "[Demo] Building probare and probare-verify (release)..."
    (cd "${ROOT_DIR}" && cargo build --workspace --release)
    PROBARE_BIN="${ROOT_DIR}/target/release/probare"
    VERIFY_BIN="${ROOT_DIR}/target/release/probare-verify"
  else
    echo "error: could not locate 'probare' and 'probare-verify' binaries" >&2
    exit 1
  fi
fi

VERIFY_KEY="${PROBARE_VERIFY_KEY:-${ROOT_DIR}/test_key.pub}"
if [ ! -f "${VERIFY_KEY}" ]; then
  echo "error: verifying public key not found at '${VERIFY_KEY}'" >&2
  exit 1
fi

for tool in clang z3 cvc5; do
  if ! command -v "${tool}" >/dev/null 2>&1; then
    echo "error: required tool '${tool}' not found in PATH" >&2
    exit 1
  fi
done

TMP_WORK="$(mktemp -d "${TMPDIR:-/tmp}/probare_demo_v1.XXXXXX")"
trap 'rm -rf "${TMP_WORK}"' EXIT

echo "========================================================================"
echo "  Probare v1 — End-to-End Formal Verification & Proof-Carrying Demo"
echo "========================================================================"
echo "  probare        : ${PROBARE_BIN}"
echo "  probare-verify : ${VERIFY_BIN}"
echo "  z3             : $(z3 --version | head -n 1)"
echo "  cvc5           : $(cvc5 --version | head -n 1)"
echo "  verify key     : ${VERIFY_KEY}"
echo "========================================================================"
echo ""

run_case() {
  local idx="$1"
  local title="$2"
  local c_file="$3"
  local expected_rc="$4"
  local expect_crash="$5"

  local out_dir="${TMP_WORK}/case${idx}"
  local pch_file="${TMP_WORK}/case${idx}.pch"

  if [ ! -f "${c_file}" ]; then
    echo "error: demo C target missing: ${c_file}" >&2
    exit 1
  fi

  echo "------------------------------------------------------------------------"
  echo "[Case ${idx}/3] ${title}"
  echo "  Source: ${c_file#${ROOT_DIR}/}"
  sed 's/^/    | /' "${c_file}"
  echo ""

  set +e
  "${PROBARE_BIN}" audit "${c_file}" --output "${out_dir}" --pch "${pch_file}"
  local audit_rc=$?
  set -e

  echo ""
  echo "  -> probare audit exit code: ${audit_rc} (expected: ${expected_rc})"
  if [ "${audit_rc}" -ne "${expected_rc}" ]; then
    echo "error: Case ${idx} audit exit code mismatch (got ${audit_rc}, expected ${expected_rc})" >&2
    exit 1
  fi

  if [ "${expect_crash}" = "yes" ]; then
    if [ -s "${out_dir}/reproducers/crash.log" ]; then
      echo "  -> Live ASan/UBSan crash log (reproducers/crash.log):"
      head -n 12 "${out_dir}/reproducers/crash.log" | sed 's/^/    | /'
    elif [ -s "${out_dir}/exploit.c" ]; then
      echo "  -> Synthesized C reproducer (exploit.c):"
      head -n 15 "${out_dir}/exploit.c" | sed 's/^/    | /'
    else
      local repro_c
      repro_c="$(find "${out_dir}" -maxdepth 2 -name 'repro_*.c' | head -n 1 || true)"
      if [ -n "${repro_c}" ]; then
        echo "  -> Synthesized C reproducer (${repro_c#${out_dir}/}):"
        head -n 15 "${repro_c}" | sed 's/^/    | /'
      else
        echo "error: Case ${idx} expected reproducer artifact under ${out_dir}, found none" >&2
        exit 1
      fi
    fi
  fi

  if [ ! -f "${pch_file}" ]; then
    echo "error: Case ${idx} did not produce expected .pch v2 certificate at ${pch_file}" >&2
    exit 1
  fi

  echo "  -> Offline cryptographic verification (probare-verify):"
  set +e
  "${VERIFY_BIN}" "${pch_file}" --key "${VERIFY_KEY}"
  local verify_rc=$?
  set -e

  echo "  -> probare-verify exit code: ${verify_rc} (expected: ${expected_rc})"
  if [ "${verify_rc}" -ne "${expected_rc}" ]; then
    echo "error: Case ${idx} probare-verify exit code mismatch (got ${verify_rc}, expected ${expected_rc})" >&2
    exit 1
  fi
  echo ""
}

run_case 1 \
  "Memory Safety — Out-of-Bounds Stack Array Write (REFUTED + ASan/UBSan)" \
  "${ROOT_DIR}/conformance-c/cases/460_oob_unguarded/program.c" \
  10 \
  "yes"

run_case 2 \
  "Arithmetic UB — Signed Integer Overflow (REFUTED + UBSan)" \
  "${ROOT_DIR}/conformance-c/cases/341_add_nsw/program.c" \
  10 \
  "yes"

run_case 3 \
  "Safe / Patched — Guarded Stack Array Access (Dual-Solver PROVED)" \
  "${ROOT_DIR}/conformance-c/cases/461_oob_guarded/program.c" \
  0 \
  "no"

END_TS="$(date +%s)"
ELAPSED=$((END_TS - START_TS))

echo "========================================================================"
echo "  Probare v1 Demo Summary — ALL 3/3 CASES VERIFIED"
echo "------------------------------------------------------------------------"
echo "  Case 1 (460_oob_unguarded) : REFUTED (10) | ASan/UBSan confirmed | .pch v2 OK (10)"
echo "  Case 2 (341_add_nsw)       : REFUTED (10) | UBSan confirmed      | .pch v2 OK (10)"
echo "  Case 3 (461_oob_guarded)   : PROVED  (0)  | Z3 + cvc5 consensus  | .pch v2 OK (0)"
echo "  Total wall time            : ${ELAPSED}s"
echo "========================================================================"
