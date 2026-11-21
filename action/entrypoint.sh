#!/usr/bin/env bash
set -euo pipefail

TARGETS_RAW="${INPUT_TARGETS:-}"
DEFAULT_FUNC="${INPUT_FUNC:-}"
K_BOUND="${INPUT_K:-16}"
SOLVERS="${INPUT_SOLVERS:-z3,cvc5}"
FUZZ_TIME="${INPUT_FUZZ_TIME:-60}"
FAIL_ON="${INPUT_FAIL_ON:-refuted}"
EMIT_PCH="${INPUT_EMIT_PCH:-true}"
EMIT_SARIF="${INPUT_EMIT_SARIF:-true}"
VERIFY_KEY="${INPUT_VERIFY_KEY:-test_key.pub}"
OUT_DIR="${INPUT_OUT_DIR:-./probare_action_out}"

if [ -z "${TARGETS_RAW}" ]; then
  echo "error: 'targets' input is required" >&2
  exit 64
fi

mkdir -p "${OUT_DIR}" "${OUT_DIR}/pch"

worst_rc=0
idx=0
last_sarif=""

# Split targets on whitespace/newlines
for spec in ${TARGETS_RAW}; do
  [ -n "${spec}" ] || continue
  if [[ "${spec}" == *:* ]]; then
    target_file="${spec%%:*}"
    func_name="${spec#*:}"
  else
    target_file="${spec}"
    func_name="${DEFAULT_FUNC}"
  fi

  if [ -z "${func_name}" ]; then
    echo "error: function name missing for target '${target_file}' (use file.c:func or set 'func' input)" >&2
    exit 64
  fi

  idx=$((idx + 1))
  target_out="${OUT_DIR}/target_${idx}"
  mkdir -p "${target_out}"

  echo "[Probare Action] Auditing ${target_file} :: ${func_name} (K=${K_BOUND}, time=${FUZZ_TIME}s, solvers=${SOLVERS})"
  set +e
  probare-fuzz audit \
    --target "${target_file}" \
    --func "${func_name}" \
    --k "${K_BOUND}" \
    --time "${FUZZ_TIME}" \
    --solvers "${SOLVERS}" \
    --out "${target_out}"
  rc=$?
  set -e

  if [ "${rc}" -eq 20 ] || [ "${rc}" -eq 64 ]; then
    worst_rc="${rc}"
  elif [ "${rc}" -eq 10 ] && [ "${worst_rc}" -ne 20 ]; then
    worst_rc=10
  elif [ "${rc}" -eq 11 ] && [ "${worst_rc}" -eq 0 ]; then
    worst_rc=11
  fi

  if [ -f "${target_out}/triage/probare_fuzz.sarif" ]; then
    last_sarif="${target_out}/triage/probare_fuzz.sarif"
  elif [ -f "${target_out}/probare_fuzz.sarif" ]; then
    last_sarif="${target_out}/probare_fuzz.sarif"
  fi

  if [ "${EMIT_PCH}" = "true" ]; then
    shopt -s nullglob
    for pch_file in "${target_out}"/*.pch "${target_out}"/triage/*.pch; do
      cp -f "${pch_file}" "${OUT_DIR}/pch/"
      echo "[Probare Action] Self-verifying ${pch_file} with probare-verify..."
      if [ -f "${VERIFY_KEY}" ] || [ "${#VERIFY_KEY}" -eq 64 ]; then
        set +e
        probare-verify "${pch_file}" --key "${VERIFY_KEY}"
        vrc=$?
        set -e
      else
        set +e
        probare-verify "${pch_file}"
        vrc=$?
        set -e
      fi
      if [ "${vrc}" -eq 20 ]; then
        echo "error: .pch self-verification failed for ${pch_file}" >&2
        exit 20
      fi
    done
    shopt -u nullglob
  fi
done

if [ "${EMIT_SARIF}" = "true" ]; then
  if [ -n "${last_sarif}" ] && [ -f "${last_sarif}" ]; then
    cp -f "${last_sarif}" "${OUT_DIR}/probare.sarif"
  else
    cat > "${OUT_DIR}/probare.sarif" <<'EOF'
{
  "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
  "version": "2.1.0",
  "runs": [
    {
      "tool": {
        "driver": {
          "name": "probare-fuzz",
          "version": "1.0.0",
          "informationUri": "https://github.com/probare/probare"
        }
      },
      "results": []
    }
  ]
}
EOF
  fi
fi

case "${FAIL_ON}" in
  none)
    if [ "${worst_rc}" -eq 20 ] || [ "${worst_rc}" -eq 64 ]; then
      exit "${worst_rc}"
    fi
    exit 0
    ;;
  refuted)
    if [ "${worst_rc}" -eq 11 ]; then
      exit 0
    fi
    exit "${worst_rc}"
    ;;
  unknown)
    exit "${worst_rc}"
    ;;
  *)
    echo "error: invalid fail-on policy '${FAIL_ON}' (expected refuted | unknown | none)" >&2
    exit 64
    ;;
esac
