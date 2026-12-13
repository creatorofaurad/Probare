#!/usr/bin/env bash
set -euo pipefail

TARGETS_RAW="${INPUT_TARGETS:-}"
UNWIND_BOUND="${INPUT_UNWIND_BOUND:-8}"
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

for target_file in ${TARGETS_RAW}; do
  [ -n "${target_file}" ] || continue
  idx=$((idx + 1))
  target_out="${OUT_DIR}/target_${idx}"
  mkdir -p "${target_out}"

  if [[ "${target_file}" == *.ll ]]; then
    echo "[Probare Action] Verifying LLVM IR ${target_file} (K=${UNWIND_BOUND})"
    set +e
    if [ "${EMIT_SARIF}" = "true" ]; then
      probare verify-ll "${target_file}" --unwind-bound "${UNWIND_BOUND}" --format sarif > "${target_out}/probare.sarif"
      rc=$?
      last_sarif="${target_out}/probare.sarif"
    else
      probare verify-ll "${target_file}" --unwind-bound "${UNWIND_BOUND}"
      rc=$?
    fi
    set -e
  else
    pch_file="${OUT_DIR}/pch/target_${idx}.pch"
    echo "[Probare Action] Auditing C target ${target_file} (K=${UNWIND_BOUND})"
    set +e
    if [ "${EMIT_PCH}" = "true" ]; then
      probare audit "${target_file}" --output "${target_out}" --unwind-bound "${UNWIND_BOUND}" --pch "${pch_file}"
      rc=$?
    else
      probare audit "${target_file}" --output "${target_out}" --unwind-bound "${UNWIND_BOUND}"
      rc=$?
    fi
    set -e

    if [ "${EMIT_SARIF}" = "true" ] && [ -f "${target_out}/target.ll" ]; then
      set +e
      probare verify-ll "${target_out}/target.ll" --unwind-bound "${UNWIND_BOUND}" --format sarif > "${target_out}/probare.sarif"
      set -e
      last_sarif="${target_out}/probare.sarif"
    fi

    if [ "${EMIT_PCH}" = "true" ] && [ -f "${pch_file}" ]; then
      echo "[Probare Action] Self-verifying ${pch_file} with probare-verify..."
      set +e
      probare-verify "${pch_file}" --key "${VERIFY_KEY}"
      vrc=$?
      set -e
      if [ "${vrc}" -ne 0 ] && [ "${vrc}" -ne 10 ] && [ "${vrc}" -ne 11 ]; then
        echo "error: .pch self-verification failed for ${pch_file} (exit ${vrc})" >&2
        exit 20
      fi
    fi
  fi

  if [ "${rc}" -eq 20 ] || [ "${rc}" -eq 64 ]; then
    worst_rc="${rc}"
  elif [ "${rc}" -eq 10 ] && [ "${worst_rc}" -ne 20 ] && [ "${worst_rc}" -ne 64 ]; then
    worst_rc=10
  elif [ "${rc}" -eq 11 ] && [ "${worst_rc}" -eq 0 ]; then
    worst_rc=11
  fi
done

if [ "${EMIT_SARIF}" = "true" ]; then
  if [ -n "${last_sarif}" ] && [ -s "${last_sarif}" ]; then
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
          "name": "probare",
          "version": "1.0.0"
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
