#!/usr/bin/env bash
# scripts/run_conformance.sh — Run the C/LLVM conformance suite (conformance-c/cases/)
# directly against `probare verify-ll` with dual-solver (Z3 + cvc5) consensus.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
CASES_DIR="${ROOT_DIR}/conformance-c/cases"

resolve_probare() {
  if [ -n "${PROBARE_BIN:-}" ] && [ -x "${PROBARE_BIN}" ]; then
    printf '%s\n' "${PROBARE_BIN}"
    return 0
  fi
  if [ -x "${ROOT_DIR}/target/release/probare" ]; then
    printf '%s\n' "${ROOT_DIR}/target/release/probare"
    return 0
  fi
  if [ -x "${ROOT_DIR}/target/debug/probare" ]; then
    printf '%s\n' "${ROOT_DIR}/target/debug/probare"
    return 0
  fi
  if [ -x "/usr/local/bin/probare" ]; then
    printf '%s\n' "/usr/local/bin/probare"
    return 0
  fi
  if command -v probare >/dev/null 2>&1; then
    command -v probare
    return 0
  fi
  return 1
}

if ! BIN="$(resolve_probare)"; then
  if [ -f "${ROOT_DIR}/Cargo.toml" ] && command -v cargo >/dev/null 2>&1; then
    echo "[Conformance] Building probare (release)..."
    (cd "${ROOT_DIR}" && cargo build --release -p probare-cli)
    BIN="${ROOT_DIR}/target/release/probare"
  else
    echo "error: unable to locate 'probare' binary" >&2
    exit 1
  fi
fi

for solver in z3 cvc5; do
  if ! command -v "${solver}" >/dev/null 2>&1; then
    echo "error: required solver '${solver}' not found in PATH" >&2
    exit 1
  fi
done

if [ ! -d "${CASES_DIR}" ]; then
  echo "error: conformance directory not found: ${CASES_DIR}" >&2
  exit 1
fi

total=0
passed=0
failed=0
fatal=0

echo "[Conformance] Running conformance-c/cases/ via: ${BIN} verify-ll"
for case_dir in "${CASES_DIR}"/*/; do
  [ -d "${case_dir}" ] || continue
  name="$(basename "${case_dir}")"
  ll_file="${case_dir}/program.ll"
  expected_file="${case_dir}/expected"

  if [ ! -f "${ll_file}" ] || [ ! -f "${expected_file}" ]; then
    echo "FAIL ${name}: missing program.ll or expected" >&2
    failed=$((failed + 1))
    continue
  fi

  total=$((total + 1))
  expected="$(tr -d '[:space:]' < "${expected_file}")"

  set +e
  json_out="$("${BIN}" verify-ll "${ll_file}" --format json 2>/dev/null)"
  rc=$?
  set -e

  got="$(printf '%s\n' "${json_out}" | sed -n 's/^[[:space:]]*"outcome":[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
  if [ -z "${got}" ]; then
    case "${rc}" in
      0) got="proved" ;;
      10) got="refuted" ;;
      11) got="unknown" ;;
      *) got="error" ;;
    esac
  fi

  case "${expected}" in
    proved) expected_rc=0 ;;
    refuted) expected_rc=10 ;;
    unknown) expected_rc=11 ;;
    unsupported) expected_rc=20 ;;
    *) expected_rc=20 ;;
  esac

  if [ "${got}" = "proved" ] && [ "${expected}" != "proved" ]; then
    echo "FATAL ${name}: UNSOUND PROVED (expected=${expected}, got=${got}, exit=${rc})" >&2
    fatal=1
    failed=$((failed + 1))
  elif [ "${got}" != "${expected}" ] || [ "${rc}" -ne "${expected_rc}" ]; then
    echo "FAIL  ${name}: expected=${expected} (exit ${expected_rc}), got=${got} (exit ${rc})" >&2
    failed=$((failed + 1))
  else
    echo "PASS  ${name}: ${got} (exit ${rc})"
    passed=$((passed + 1))
  fi
done

echo "[Conformance] Summary: ${passed}/${total} passed, ${failed} failed."
if [ "${fatal}" -ne 0 ]; then
  echo "FATAL: soundness violation detected (unexpected PROVED)." >&2
  exit 20
fi
if [ "${failed}" -ne 0 ] || [ "${total}" -eq 0 ]; then
  exit 1
fi
