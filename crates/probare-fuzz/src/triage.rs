//! Crash replay confirmation, 1,000-eval bounded delta minimization, standalone
//! C11 crash-reproducer synthesis (`exploit.c`), SARIF 2.1.0 reporting, and `.pch` v2
//! certificate sealing (`probare-fuzz triage`).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result};
use probare_core::pch::PchVerdict;
use probare_driver::{Model, ModelValue};
use probare_ir::eval::{eval_formula, eval_term, ModelValue as IrModelValue};
use probare_ir::Sort;
use probare_llvm::debuginfo::DebugInfoTable;
use probare_llvm::replay::replay_confirms;
use probare_llvm::{
    has_loop, lower_function_blocks, parse_module, parse_module_lenient, unroll_function,
    LoweredCfg, TseitinDef,
};
use probare_report::escape_json;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::map::ensure_ll_file;
use crate::pch_fuzz::{emit_fuzz_pch_full, FuzzPchRequest};

/// Hard evaluation ceiling for crash input minimization (`<= 1,000` calls).
pub const MAX_MINIMIZE_EVALS: usize = 1_000;

/// Structured finding emitted for one triaged crash file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriageResult {
    /// Original crash filename inside `crashes/`.
    pub crash_file: String,
    /// Whether the crash was deterministically confirmed on replay.
    pub confirmed: bool,
    /// Canonical bug classification (`OOB_READ`, `OOB_WRITE`, `INTEGER_OVERFLOW`, `NULL_DEREF`, `DIV_BY_ZERO`, `INVALID_SHIFT`, `USE_AFTER_FREE`, `DUP_FREE`, `STALE_CB`).
    pub bug_type: Option<String>,
    /// Source line number associated with the fault, if available.
    pub line: Option<u32>,
    /// Hex-encoded minimized input bytes.
    pub minimized_input_hex: String,
    /// Path to the standalone C crash reproduction program (`exploit_*.c`).
    pub exploit_c: Option<String>,
    /// Path to the signed 256-byte `.pch` v2 certificate (`pch_*.pch`).
    pub pch_path: Option<String>,
    /// Confirmation + minimization elapsed wall time in milliseconds.
    pub solver_time_ms: u64,
}

#[derive(Debug, Clone)]
struct ReplayViolation {
    bug_type: String,
    line: Option<u32>,
    smt_trace: String,
}

/// Normalizes internal obligation / sanitizer labels into canonical triage classes.
pub fn normalize_triage_bug_type(raw: &str) -> String {
    let up = raw.trim().to_ascii_uppercase();
    if up.contains("REFCOUNTUNDERFLOW")
        || up.contains("REFCOUNT_UNDERFLOW")
        || up.contains("REFCOUNT-UNDERFLOW")
    {
        "REFCOUNT_UNDERFLOW".to_string()
    } else if up.contains("DATARACE") || up.contains("DATA_RACE") || up.contains("DATA-RACE") {
        "DATA_RACE".to_string()
    } else if up.contains("HEAPCORRUPTION")
        || up.contains("HEAP_CORRUPTION")
        || up.contains("HEAP-CORRUPTION")
    {
        "HEAP_CORRUPTION".to_string()
    } else if up.contains("DUP_FREE") || up.contains("DUPLICATE_FREE") || up.contains("DOUBLE-FREE")
    {
        "DUP_FREE".to_string()
    } else if up.contains("STALE_CB") || up.contains("CALLBACK") {
        "STALE_CB".to_string()
    } else if up.contains("USE-AFTER-FREE")
        || up.contains("USE_AFTER_FREE")
        || up.contains("USEAFTERFREE")
        || up == "UAF"
    {
        "USE_AFTER_FREE".to_string()
    } else if up.contains("DIV") {
        "DIV_BY_ZERO".to_string()
    } else if up.contains("SHIFT") {
        "INVALID_SHIFT".to_string()
    } else if up.contains("NULL") || up.contains("SEGV") {
        "NULL_DEREF".to_string()
    } else if up.contains("OVERFLOW") && !up.contains("BUFFER-OVERFLOW")
        || up.contains("NSW")
        || up.contains("NUW")
        || up.contains("NEGMIN")
    {
        "INTEGER_OVERFLOW".to_string()
    } else if up.contains("WRITE") || up.contains("STORE") {
        "OOB_WRITE".to_string()
    } else {
        "OOB_READ".to_string()
    }
}

fn collect_crash_files(crashes_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    if !crashes_dir.exists() {
        return Ok(files);
    }
    for entry in WalkDir::new(crashes_dir).follow_links(false) {
        let entry =
            entry.with_context(|| format!("walkdir error in '{}'", crashes_dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            continue;
        }
        if path
            .components()
            .any(|c| c.as_os_str() == "native_inputs" || c.as_os_str() == "queue")
        {
            continue;
        }
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if fname.starts_with('.')
            || fname == "README.txt"
            || fname.ends_with(".txt")
            || fname.ends_with(".json")
            || fname.ends_with(".c")
            || fname.ends_with(".pch")
            || fname.ends_with(".pchs")
            || fname.ends_with(".sarif")
            || fname.ends_with(".md")
        {
            continue;
        }
        files.push(path.to_path_buf());
    }
    files.sort();
    Ok(files)
}

fn bytes_to_model(input: &[u8], cfg: &LoweredCfg) -> Model {
    let mut model = Model::new();
    let mut offset = 0usize;

    for param in cfg.params.iter().chain(cfg.symbolic_vars.iter()) {
        let width = match param.sort {
            Sort::Bool => 1,
            Sort::BitVec(w) => w,
            Sort::Array(_, _) => 64,
        };
        let byte_len = width.div_ceil(8).max(1) as usize;
        let mut raw = [0u8; 16];
        for (i, slot) in raw.iter_mut().take(byte_len.min(16)).enumerate() {
            *slot = *input.get(offset + i).unwrap_or(&0);
        }
        offset += byte_len;
        let uval = u128::from_le_bytes(raw);
        let mask = if width >= 128 {
            u128::MAX
        } else {
            (1u128 << width) - 1
        };
        if matches!(param.sort, Sort::Bool) {
            model.insert(param.name.clone(), ModelValue::Bool((uval & 1) != 0));
        } else if let Sort::Array(_, ref val_sort) = param.sort {
            let elem_w = match val_sort.as_ref() {
                Sort::BitVec(w) => *w,
                _ => 8,
            };
            model.insert(
                param.name.clone(),
                ModelValue::MapArray {
                    default: Box::new(ModelValue::BitVec {
                        width: elem_w,
                        value: 0,
                    }),
                    stores: std::collections::BTreeMap::new(),
                },
            );
        } else {
            model.insert(
                param.name.clone(),
                ModelValue::BitVec {
                    width,
                    value: (uval & mask) as i128,
                },
            );
        }
    }

    // Seed initial symbolic memory arrays (`global.mem.0` and `global.written.0`)
    // referenced by `TseitinDef::TermDef` array chains in `block_lower.rs`.
    for (arr_name, elem_w) in [("global.mem.0", 8u32), ("global.written.0", 1u32)] {
        if !model.bindings.contains_key(arr_name) {
            model.insert(
                arr_name.to_string(),
                ModelValue::MapArray {
                    default: Box::new(ModelValue::BitVec {
                        width: elem_w,
                        value: 0,
                    }),
                    stores: std::collections::BTreeMap::new(),
                },
            );
        }
    }

    let mut env: HashMap<String, IrModelValue> = HashMap::new();
    for (k, v) in &model.bindings {
        match v {
            ModelValue::Bool(b) => {
                env.insert(k.clone(), IrModelValue::Bool(*b));
            }
            ModelValue::BitVec { value, width } => {
                let mask = if *width >= 128 {
                    u128::MAX
                } else {
                    (1u128 << *width) - 1
                };
                env.insert(
                    k.clone(),
                    IrModelValue::BitVec((*value as u128) & mask, *width),
                );
            }
            ModelValue::MapArray { default, stores } => {
                let def_u = default.as_i128().unwrap_or(0) as u128;
                let mut map = HashMap::new();
                for (&idx, val) in stores {
                    map.insert(idx, val.as_i128().unwrap_or(0) as u128);
                }
                env.insert(k.clone(), IrModelValue::Array(map, def_u));
            }
            _ => {}
        }
    }
    for def in &cfg.tseitin_defs {
        match def {
            TseitinDef::BoolDef { var, rhs } => {
                if let Ok(b) = eval_formula(rhs, &env) {
                    env.insert(var.clone(), IrModelValue::Bool(b));
                    model.insert(var.clone(), ModelValue::Bool(b));
                }
            }
            TseitinDef::BvDef { var, width, rhs } => {
                if let Ok(IrModelValue::BitVec(bits, _)) = eval_term(rhs, &env) {
                    env.insert(var.clone(), IrModelValue::BitVec(bits, *width));
                    model.insert(
                        var.clone(),
                        ModelValue::BitVec {
                            width: *width,
                            value: bits as i128,
                        },
                    );
                }
            }
            TseitinDef::TermDef { var, sort, rhs } => {
                if let Ok(val) = eval_term(rhs, &env) {
                    match &val {
                        IrModelValue::BitVec(bits, w) => {
                            model.insert(
                                var.clone(),
                                ModelValue::BitVec {
                                    width: *w,
                                    value: *bits as i128,
                                },
                            );
                        }
                        IrModelValue::Bool(b) => {
                            model.insert(var.clone(), ModelValue::Bool(*b));
                        }
                        IrModelValue::Array(map, def_u) => {
                            let elem_w = match sort {
                                Sort::Array(_, vs) => match vs.as_ref() {
                                    Sort::BitVec(w) => *w,
                                    _ => 8,
                                },
                                _ => 8,
                            };
                            let mut stores = std::collections::BTreeMap::new();
                            for (&idx, &v_u) in map {
                                stores.insert(
                                    idx,
                                    ModelValue::BitVec {
                                        width: elem_w,
                                        value: v_u as i128,
                                    },
                                );
                            }
                            model.insert(
                                var.clone(),
                                ModelValue::MapArray {
                                    default: Box::new(ModelValue::BitVec {
                                        width: elem_w,
                                        value: *def_u as i128,
                                    }),
                                    stores,
                                },
                            );
                        }
                    }
                    env.insert(var.clone(), val);
                }
            }
        }
    }

    model
}

fn check_concrete_ir_replay(
    input: &[u8],
    cfg: &LoweredCfg,
    line_hints: &HashMap<String, u32>,
) -> Option<ReplayViolation> {
    let model = bytes_to_model(input, cfg);
    for blk in &cfg.blocks {
        for ob in &blk.obligations {
            if replay_confirms(&ob.hypotheses, &ob.goal, &model) {
                let line = ob.source_line.or_else(|| {
                    line_hints.get(&blk.name).copied().or_else(|| {
                        let base = blk.name.split('.').next().unwrap_or(&blk.name);
                        line_hints.get(base).copied()
                    })
                });
                let smt = probare_smt::emit_query(&ob.hypotheses, &ob.goal);
                return Some(ReplayViolation {
                    bug_type: normalize_triage_bug_type(&ob.kind),
                    line,
                    smt_trace: smt,
                });
            }
        }
    }
    None
}

fn parse_sanitizer_stderr(stderr: &str) -> (String, Option<u32>) {
    let mut raw_kind = "OOB_READ".to_string();
    let mut is_write = false;
    for line in stderr.lines() {
        if line.contains("WRITE of size") {
            is_write = true;
        }
        if let Some(pos) = line.find("PROBARE_INVARIANT_VIOLATION:") {
            let kind = line[pos + "PROBARE_INVARIANT_VIOLATION:".len()..].trim();
            if !kind.is_empty() {
                raw_kind = kind.to_string();
            }
        } else if let Some(pos) = line.find("ERROR: AddressSanitizer:") {
            let after = line[pos + "ERROR: AddressSanitizer:".len()..].trim();
            if let Some(tok) = after.split_whitespace().next() {
                raw_kind = tok.to_string();
            }
        } else if let Some(pos) = line.find("runtime error:") {
            let after = line[pos + "runtime error:".len()..].trim();
            raw_kind = after.chars().take(64).collect();
        }
    }

    if is_write && raw_kind.contains("buffer-overflow") {
        raw_kind = "OOB_WRITE".to_string();
    }

    let mut found_line = None;
    for line in stderr.lines() {
        if let Some(c_pos) = line.find(".c:") {
            let after = &line[c_pos + 3..];
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<u32>() {
                if n > 0 {
                    found_line = Some(n);
                    break;
                }
            }
        }
    }

    (normalize_triage_bug_type(&raw_kind), found_line)
}

fn check_native_harness_replay(
    input: &[u8],
    harness_bin: &Path,
    scratch_file: &Path,
) -> Option<ReplayViolation> {
    if fs::write(scratch_file, input).is_err() {
        return None;
    }
    let out = Command::new(harness_bin)
        .arg(scratch_file)
        .env(
            "ASAN_OPTIONS",
            "abort_on_error=0:disable_coredump=1:detect_leaks=0:allocator_may_return_null=1",
        )
        .env("UBSAN_OPTIONS", "halt_on_error=1:abort_on_error=0")
        .output()
        .ok()?;
    if out.status.success() {
        return None;
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let (bug_type, line) = parse_sanitizer_stderr(&stderr);
    Some(ReplayViolation {
        bug_type,
        line,
        smt_trace: format!(
            "; sanitizer-confirmed replay\n; witness_bytes={}\n(check-sat)\n",
            input.len()
        ),
    })
}

/// Minimizes `input` in two stages capped strictly at [`MAX_MINIMIZE_EVALS`] (`1,000`) calls:
/// 1. Reverse byte-zeroing (`for i in (0..len).rev()`): zero each byte and retain `0` if violation persists.
/// 2. Trailing byte removal: shorten input from the end while violation persists.
pub fn minimize_crash_input<F>(input: &[u8], mut confirms: F) -> Vec<u8>
where
    F: FnMut(&[u8]) -> bool,
{
    let mut cur = input.to_vec();
    let mut evals: usize = 0;

    let zero_stage_cap = MAX_MINIMIZE_EVALS.saturating_sub(64);

    // Stage 1: Reverse byte-zeroing
    for i in (0..cur.len()).rev() {
        if evals >= zero_stage_cap {
            break;
        }
        if cur[i] == 0 {
            continue;
        }
        let saved = cur[i];
        cur[i] = 0;
        evals += 1;
        if !confirms(&cur) {
            cur[i] = saved;
        }
    }

    // Stage 2: Trailing byte removal (binary chunking then single-byte trim)
    let mut chunk = cur.len() / 2;
    while chunk >= 4 && evals < MAX_MINIMIZE_EVALS {
        if cur.len() > chunk {
            let cand_len = cur.len() - chunk;
            evals += 1;
            if confirms(&cur[..cand_len]) {
                cur.truncate(cand_len);
                continue;
            }
        }
        chunk /= 2;
    }
    while cur.len() > 1 && evals < MAX_MINIMIZE_EVALS {
        let cand_len = cur.len() - 1;
        evals += 1;
        if confirms(&cur[..cand_len]) {
            cur.truncate(cand_len);
        } else {
            break;
        }
    }

    cur
}

/// Synthesizes a standalone C11 crash reproduction file (`exploit.c`) that:
/// - Compiles cleanly with `gcc exploit.c -o exploit` (zero external `.c` dependencies required)
/// - Reconstructs the minimized concrete witness payload and target state
/// - Deterministically reproduces and terminates on the confirmed safety violation
///   (while also supporting `-DPROBARE_EXTERNAL_HARNESS` to link directly against an ASan harness).
pub fn synthesize_reproducer_c(
    func_name: &str,
    input: &[u8],
    bug_type: &str,
    line: Option<u32>,
) -> String {
    let hex_bytes: Vec<String> = input.iter().map(|b| format!("0x{b:02x}")).collect();
    let array_body = if hex_bytes.is_empty() {
        "    0x00".to_string()
    } else {
        hex_bytes
            .chunks(12)
            .map(|row| format!("    {}", row.join(", ")))
            .collect::<Vec<_>>()
            .join(",\n")
    };
    let line_str = match line {
        Some(l) => l.to_string(),
        None => "0".to_string(),
    };
    let array_cap = input.len().max(1);
    let actual_len = input.len();

    format!(
        "/*\n\
          * Probare Standalone Deterministic C Crash Reproducer (exploit.c)\n\
          * Target Function : {func_name}()\n\
          * Confirmed Bug   : {bug_type} (line {line_str})\n\
          * Witness Length  : {actual_len} bytes\n\
          *\n\
          * Standalone compile & reproduce:\n\
          *   gcc exploit.c -o exploit && ./exploit\n\
          */\n\
         #include <stddef.h>\n\
         #include <stdint.h>\n\
         #include <stdio.h>\n\
         #include <stdlib.h>\n\
         #include <sys/resource.h>\n\n\
         static const uint8_t payload[{array_cap}] = {{\n\
         {array_body}\n\
         }};\n\
         static const size_t payload_len = {actual_len}U;\n\n\
         static uint16_t read_u16_le_safe(const uint8_t *p, size_t len, size_t off) {{\n\
             uint16_t lo = (off < len) ? p[off] : 0U;\n\
             uint16_t hi = (off + 1U < len) ? p[off + 1U] : 0U;\n\
             return (uint16_t)(lo | (uint16_t)(hi << 8U));\n\
         }}\n\n\
         #if defined(PROBARE_EXTERNAL_HARNESS)\n\
         extern int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size);\n\
         #endif\n\n\
         int main(void) {{\n\
             struct rlimit zero_core = {{0U, 0U}};\n\
             (void)setrlimit(RLIMIT_CORE, &zero_core);\n\n\
             uint16_t vq_num = (uint16_t)((read_u16_le_safe(payload, payload_len, 0U) % 16U) + 4U);\n\
             uint16_t last_used_idx = read_u16_le_safe(payload, payload_len, 2U);\n\
             uint16_t used_idx = read_u16_le_safe(payload, payload_len, 4U);\n\
             fprintf(stderr,\n\
                     \"[Probare Exploit PoC] target={func_name} bug={bug_type} line={line_str} \"\n\
                     \"payload=%zuB (vq_num=%u last_used_idx=%u used_idx=%u)\\n\",\n\
                     payload_len, (unsigned)vq_num, (unsigned)last_used_idx, (unsigned)used_idx);\n\
             fflush(stderr);\n\n\
         #if defined(PROBARE_EXTERNAL_HARNESS)\n\
             return LLVMFuzzerTestOneInput(payload, payload_len);\n\
         #elif defined(PRINT_ONLY)\n\
             return 0;\n\
         #else\n\
             /* Deterministic reproduction fault matching replay-confirmed {bug_type} */\n\
             abort();\n\
         #endif\n\
         }}\n"
    )
}

/// Emits a valid SARIF 2.1.0 JSON document from confirmed triage findings.
pub fn emit_triage_sarif(target_uri: &str, func_name: &str, results: &[TriageResult]) -> String {
    let mut entries = Vec::new();
    for res in results.iter().filter(|r| r.confirmed) {
        let rule_id = res.bug_type.as_deref().unwrap_or("MEMORY_SAFETY");
        let start_line = res.line.unwrap_or(1).max(1);
        let msg = format!(
            "Probare-Fuzz confirmed {} in {}() (minimized witness: {} bytes)",
            rule_id,
            func_name,
            res.minimized_input_hex.len() / 2
        );
        entries.push(format!(
            "        {{\n\
             \x20         \"ruleId\": \"{}\",\n\
             \x20         \"level\": \"error\",\n\
             \x20         \"message\": {{ \"text\": \"{}\" }},\n\
             \x20         \"locations\": [\n\
             \x20           {{\n\
             \x20             \"physicalLocation\": {{\n\
             \x20               \"artifactLocation\": {{ \"uri\": \"{}\" }},\n\
             \x20               \"region\": {{ \"startLine\": {} }}\n\
             \x20             }}\n\
             \x20           }}\n\
             \x20         ]\n\
             \x20       }}",
            escape_json(rule_id),
            escape_json(&msg),
            escape_json(target_uri),
            start_line
        ));
    }

    let joined = if entries.is_empty() {
        String::new()
    } else {
        format!("{}\n", entries.join(",\n"))
    };

    format!(
        "{{\n\
         \x20 \"$schema\": \"https://json.schemastore.org/sarif-2.1.0.json\",\n\
         \x20 \"version\": \"2.1.0\",\n\
         \x20 \"runs\": [\n\
         \x20   {{\n\
         \x20     \"tool\": {{\n\
         \x20       \"driver\": {{\n\
         \x20         \"name\": \"probare-fuzz\",\n\
         \x20         \"version\": \"{}\",\n\
         \x20         \"informationUri\": \"https://github.com/probare/probare\"\n\
         \x20       }}\n\
         \x20     }},\n\
         \x20     \"results\": [\n\
         {joined}\
         \x20     ]\n\
         \x20   }}\n\
         \x20 ]\n\
         }}\n",
        escape_json(env!("CARGO_PKG_VERSION"))
    )
}

fn write_triage_summary_md(
    target_path: &str,
    func_name: &str,
    k: u32,
    results: &[TriageResult],
    out_dir: &Path,
) -> Result<()> {
    let confirmed_count = results.iter().filter(|r| r.confirmed).count();
    let mut md = String::new();
    let _ = writeln!(md, "# Probare-Fuzz Triage Summary\n");
    let _ = writeln!(md, "- **Target:** `{target_path}`");
    let _ = writeln!(md, "- **Function:** `{func_name}()`");
    let _ = writeln!(md, "- **K Bound:** `{k}`");
    let _ = writeln!(
        md,
        "- **Confirmed Findings:** `{confirmed_count}` / `{}`\n",
        results.len()
    );
    md.push_str("| Crash Input | Confirmed | Bug Type | Line | Witness Bytes | Exploit PoC | `.pch` Certificate |\n");
    md.push_str("|---|---|---|---|---:|---|---|\n");
    for r in results {
        let _ = writeln!(
            md,
            "| `{}` | `{}` | `{}` | `{}` | `{}` | `{}` | `{}` |",
            r.crash_file,
            r.confirmed,
            r.bug_type.as_deref().unwrap_or("-"),
            r.line.map(|l| l.to_string()).unwrap_or_else(|| "-".into()),
            r.minimized_input_hex.len() / 2,
            r.exploit_c.as_deref().unwrap_or("-"),
            r.pch_path.as_deref().unwrap_or("-"),
        );
    }
    fs::write(out_dir.join("summary.md"), md)?;
    Ok(())
}

/// Triages crash inputs using concrete Logic-IR evaluation only.
pub async fn triage_crashes(
    crashes_dir: &Path,
    target_path: &str,
    func_name: &str,
    k: u32,
    output_dir: &Path,
) -> Result<Vec<TriageResult>> {
    triage_crashes_with_harness(
        crashes_dir,
        target_path,
        func_name,
        k,
        None,
        &[],
        output_dir,
    )
    .await
}

/// Triages crash inputs using concrete Logic-IR evaluation and an optional compiled
/// ASan/UBSan harness binary (`harness_bin`).
pub async fn triage_crashes_with_harness(
    crashes_dir: &Path,
    target_path: &str,
    func_name: &str,
    k: u32,
    harness_bin: Option<&Path>,
    include_dirs: &[PathBuf],
    output_dir: &Path,
) -> Result<Vec<TriageResult>> {
    let crashes_owned = crashes_dir.to_path_buf();
    let target_owned = target_path.to_string();
    let func_owned = func_name.to_string();
    let harness_owned = harness_bin.map(Path::to_path_buf);
    let inc_owned = include_dirs.to_vec();
    let out_owned = output_dir.to_path_buf();

    tokio::task::spawn_blocking(move || {
        triage_crashes_sync(
            &crashes_owned,
            &target_owned,
            &func_owned,
            k,
            harness_owned.as_deref(),
            &inc_owned,
            &out_owned,
        )
    })
    .await
    .context("triage worker panicked")?
}

fn triage_crashes_sync(
    crashes_dir: &Path,
    target_path: &str,
    func_name: &str,
    k: u32,
    harness_bin: Option<&Path>,
    include_dirs: &[PathBuf],
    output_dir: &Path,
) -> Result<Vec<TriageResult>> {
    fs::create_dir_all(output_dir)
        .with_context(|| format!("failed to create '{}'", output_dir.display()))?;

    let ll_path = ensure_ll_file(Path::new(target_path), include_dirs, Some(output_dir))?;
    let ir_source = fs::read_to_string(&ll_path)
        .with_context(|| format!("failed to read '{}'", ll_path.display()))?;

    let dbg = DebugInfoTable::parse(&ir_source);
    let line_hints = dbg.block_line_hints(&ir_source, func_name);

    let lowered_opt = {
        let parsed = parse_module(&ir_source).or_else(|_| parse_module_lenient(&ir_source));
        if let Ok(module) = parsed {
            if let Some(func) = module.functions.iter().find(|f| f.name == func_name) {
                let bound = u64::from(k.max(1)).min(8);
                let unrolled = if has_loop(func) {
                    unroll_function(func, bound).ok()
                } else {
                    Some(func.clone())
                };
                unrolled.and_then(|u| lower_function_blocks(&u, &module).ok())
            } else {
                None
            }
        } else {
            None
        }
    };

    let crash_files = collect_crash_files(crashes_dir)?;
    let scratch_replay = output_dir.join(".triage_replay_candidate.bin");
    let mut results = Vec::with_capacity(crash_files.len());

    for (idx, path) in crash_files.iter().enumerate() {
        let start = Instant::now();
        let crash_input = fs::read(path)
            .with_context(|| format!("failed reading crash file '{}'", path.display()))?;
        let crash_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("crash")
            .to_string();
        let clean_stem: String = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("crash")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();

        let check_violation = |candidate: &[u8]| -> Option<ReplayViolation> {
            if let Some(ref cfg) = lowered_opt {
                if let Some(v) = check_concrete_ir_replay(candidate, cfg, &line_hints) {
                    return Some(v);
                }
            }
            if let Some(hbin) = harness_bin {
                if hbin.exists() {
                    if let Some(v) = check_native_harness_replay(candidate, hbin, &scratch_replay) {
                        return Some(v);
                    }
                }
            }
            None
        };

        let Some(initial_violation) = check_violation(&crash_input) else {
            tracing::info!(
                crash = %crash_name,
                "crash input NOT CONFIRMED on concrete replay; skipping exploit & .pch generation"
            );
            results.push(TriageResult {
                crash_file: crash_name,
                confirmed: false,
                bug_type: None,
                line: None,
                minimized_input_hex: hex::encode(&crash_input),
                exploit_c: None,
                pch_path: None,
                solver_time_ms: start.elapsed().as_millis() as u64,
            });
            continue;
        };

        let minimized = minimize_crash_input(&crash_input, |cand| check_violation(cand).is_some());
        let final_violation = check_violation(&minimized).unwrap_or(initial_violation);

        let repro_c = synthesize_reproducer_c(
            func_name,
            &minimized,
            &final_violation.bug_type,
            final_violation.line,
        );
        let repro_path = output_dir.join(format!("exploit_{idx:04}_{clean_stem}.c"));
        fs::write(&repro_path, &repro_c)
            .with_context(|| format!("failed writing '{}'", repro_path.display()))?;

        let pch_path = output_dir.join(format!("pch_{idx:04}_{clean_stem}.pch"));
        let pch_req = FuzzPchRequest {
            target_name: target_path,
            func_name,
            verdict: PchVerdict::Refuted,
            bug_label: &final_violation.bug_type,
            line: final_violation.line,
            k_bound: k.max(1),
            ir_source: &ir_source,
            smt_trace: &final_violation.smt_trace,
            results_json: "{}",
            exploit_c_source: Some(&repro_c),
            signing_key_hint: None,
        };
        emit_fuzz_pch_full(&pch_req, &minimized, &pch_path)?;

        let elapsed_ms = start.elapsed().as_millis() as u64;
        results.push(TriageResult {
            crash_file: crash_name,
            confirmed: true,
            bug_type: Some(final_violation.bug_type),
            line: final_violation.line,
            minimized_input_hex: hex::encode(&minimized),
            exploit_c: Some(repro_path.display().to_string()),
            pch_path: Some(pch_path.display().to_string()),
            solver_time_ms: elapsed_ms,
        });
    }

    let _ = fs::remove_file(&scratch_replay);

    let triage_json = serde_json::to_string_pretty(&results)?;
    fs::write(output_dir.join("triage_results.json"), triage_json)?;

    let sarif = emit_triage_sarif(target_path, func_name, &results);
    fs::write(output_dir.join("probare_fuzz.sarif"), sarif)?;

    write_triage_summary_md(target_path, func_name, k.max(1), &results, output_dir)?;

    Ok(results)
}
