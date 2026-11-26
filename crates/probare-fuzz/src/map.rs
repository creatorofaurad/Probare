//! Basic-block-level formal verification mapper (`probare-fuzz map`).
//!
//! Compiles C targets to LLVM SSA IR (when `.c` is supplied), unrolls natural loops
//! to bound `K`, lowers the CFG via linear-space Tseitin encoding (`block_lower.rs`),
//! and runs **dual-solver consensus (`Z3` + `cvc5`)** per basic block:
//! - `PROVED`: Dead/unreachable (`PC(B)` constant-false or dual-solver `Unsat`) or
//!   locally pure & dual-solver proved safe -> pruned from directed fuzzing.
//! - `REFUTED`: Reachable safety violation confirmed by concrete Logic-IR replay.
//! - `UNKNOWN`: Reachable unproved / loop-unwind / external-FFI-havoc / capped blocks
//!   -> directed fuzzing targets with serialized SMT-LIB2 path constraints.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use probare_core::ReplayResult as CoreReplay;
use probare_driver::{is_available, run_solver, SolverAnswer, SolverConfig};
use probare_ir::{Formula, Sort};
use probare_llvm::debuginfo::DebugInfoTable;
use probare_llvm::lower::Obligation;
use probare_llvm::replay::replay_confirms;
use probare_llvm::{
    has_loop, lower_function_blocks, parse_module, parse_module_lenient, unroll_function,
};
use probare_smt::{emit_get_value, emit_query};
use probare_solver::emit_probare_formula;
use probare_verdict::{combine_dual_solver, Outcome};
use serde::{Deserialize, Serialize};

/// Per-solver timeout used during block-level map construction.
const MAP_SOLVER_TIMEOUT_SECS: u64 = 10;

/// Hard block cap required by specification: functions exceeding 1,000 blocks after
/// unrolling emit a warning, analyze the first 1,000 blocks, and mark excess `UNKNOWN`.
pub const MAX_MAP_BLOCKS: usize = 1_000;

/// Adaptive nested-loop target size keeping multi-nested loops fast while respecting [`MAX_MAP_BLOCKS`].
const NESTED_LOOP_SOFT_CAP: usize = 128;

/// Serializes external dual-solver subprocess waves across test threads.
static DUAL_SOLVER_GATE: Mutex<()> = Mutex::new(());

/// Tri-state block verification classification for directed fuzzing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VerdictStatus {
    /// Unreachable under dual-solver consensus or locally proved safe.
    Proved,
    /// Reachable safety violation confirmed by concrete model replay.
    Refuted,
    /// Reachable block with unproved obligations, loop unwind cutoff, external call, or block cap.
    Unknown,
}

/// Metadata describing a symbolic bit-vector parameter or external read variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParamSpec {
    /// Qualified SMT variable name.
    pub name: String,
    /// Bit width in the SMT encoding.
    pub bit_width: u32,
}

/// Formal verification verdict and path constraint for one basic block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockVerdict {
    /// Numeric basic-block index in topological order.
    pub block_id: u32,
    /// LLVM basic-block label.
    pub block_label: String,
    /// Parent function name.
    pub func_name: String,
    /// Source line number from `!dbg !DILocation`, if available.
    pub line_hint: Option<u32>,
    /// Block verdict (`PROVED`, `REFUTED`, `UNKNOWN`).
    pub verdict: VerdictStatus,
    /// Concise diagnostic rationale for the verdict.
    pub reason: String,
    /// Whether this block ends in `ret` / `unreachable` (no outgoing CFG edges).
    pub is_terminal: bool,
    /// Complete SMT-LIB2 satisfiability query for `UNKNOWN` / `REFUTED` blocks.
    pub path_constraint: Option<String>,
    /// Concrete counterexample description when `verdict == REFUTED`.
    pub counterexample: Option<String>,
    /// Human-readable incoming branch guard description.
    pub guard_description: Option<String>,
}

/// Serialized block-level verification map emitted by `probare-fuzz map`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbareMap {
    /// Original target path supplied by the caller (`.ll` or `.c`).
    pub target_file: String,
    /// Resolved `.ll` file path analyzed by the mapper.
    pub resolved_ll_path: String,
    /// Target function name.
    pub function: String,
    /// Effective loop unrolling bound `K`.
    pub k_bound: u32,
    /// Scalar function parameters in declaration order.
    pub params: Vec<ParamSpec>,
    /// Symbolic external-memory variables in discovery order.
    pub symbolic_vars: Vec<ParamSpec>,
    /// Total basic blocks in the map.
    pub total_blocks: usize,
    /// Block IDs classified `PROVED` (pruned).
    pub pruned_block_ids: Vec<u32>,
    /// Block IDs classified `UNKNOWN` (fuzzer targets).
    pub unknown_block_ids: Vec<u32>,
    /// Block IDs classified `REFUTED` (statically confirmed bugs).
    pub refuted_block_ids: Vec<u32>,
    /// Detailed per-block records.
    pub blocks: Vec<BlockVerdict>,
}

/// Compiles a `.c` source file into textual LLVM SSA IR (`.ll`) with `-O1 -g`,
/// or validates and returns `target_path` directly when already `.ll`.
pub fn ensure_ll_file(
    target_path: &Path,
    include_dirs: &[PathBuf],
    out_dir: Option<&Path>,
) -> Result<PathBuf> {
    let ext = target_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if ext == "ll" {
        if !target_path.exists() {
            bail!("LLVM IR target '{}' does not exist", target_path.display());
        }
        return Ok(target_path.to_path_buf());
    }
    if ext != "c" {
        bail!(
            "unsupported target extension for '{}' (expected .ll or .c)",
            target_path.display()
        );
    }
    if !target_path.exists() {
        bail!("C target '{}' does not exist", target_path.display());
    }

    let stem = target_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("target");
    let dest_dir = match out_dir {
        Some(d) => {
            fs::create_dir_all(d).with_context(|| format!("failed to create '{}'", d.display()))?;
            d.to_path_buf()
        }
        None => std::env::temp_dir().join("probare_fuzz_ir"),
    };
    fs::create_dir_all(&dest_dir)
        .with_context(|| format!("failed to create '{}'", dest_dir.display()))?;
    let ll_out = dest_dir.join(format!("{stem}.ll"));

    let mut cmd = Command::new("clang");
    cmd.args([
        "-O1",
        "-fno-vectorize",
        "-fno-slp-vectorize",
        "-fno-unroll-loops",
        "-fno-inline",
        "-S",
        "-emit-llvm",
        "-fno-discard-value-names",
        "-g",
        "-DPROBARE_LLVM",
    ]);
    for inc in include_dirs {
        cmd.arg(format!("-I{}", inc.display()));
    }
    if let Some(parent) = target_path.parent() {
        if !parent.as_os_str().is_empty() {
            cmd.arg(format!("-I{}", parent.display()));
        }
    }
    cmd.arg(target_path).arg("-o").arg(&ll_out);

    let output = cmd
        .output()
        .context("failed to execute clang to emit LLVM IR")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "clang failed compiling '{}' to LLVM IR:\n{}",
            target_path.display(),
            stderr.trim()
        );
    }

    Ok(ll_out)
}

/// Checks an obligation `(hypotheses => goal)` with dual-solver consensus (`Z3` + `cvc5`)
/// and concrete evaluator replay, returning `(Outcome, optional_cex_summary)`.
fn check_dual_obligation(ob: &Obligation, timeout: Duration) -> (Outcome, Option<String>) {
    let _guard = DUAL_SOLVER_GATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let phase1 = emit_query(&ob.hypotheses, &ob.goal);
    let z3_cfg = SolverConfig::z3(timeout);
    let cvc5_cfg = SolverConfig::cvc5(timeout);

    let mut z3_ans = if is_available("z3") {
        run_solver(&z3_cfg, &phase1).unwrap_or(SolverAnswer::Crash)
    } else {
        SolverAnswer::Missing
    };
    let mut cvc5_ans = if is_available("cvc5") {
        run_solver(&cvc5_cfg, &phase1).unwrap_or(SolverAnswer::Crash)
    } else {
        SolverAnswer::Missing
    };

    if matches!(z3_ans, SolverAnswer::Sat(_)) || matches!(cvc5_ans, SolverAnswer::Sat(_)) {
        if let Some(gv) = emit_get_value(&ob.hypotheses, &ob.goal) {
            let phase2 = format!("{phase1}{gv}");
            if matches!(z3_ans, SolverAnswer::Sat(_)) && is_available("z3") {
                z3_ans = run_solver(&z3_cfg, &phase2).unwrap_or(SolverAnswer::Crash);
            }
            if matches!(cvc5_ans, SolverAnswer::Sat(_)) && is_available("cvc5") {
                cvc5_ans = run_solver(&cvc5_cfg, &phase2).unwrap_or(SolverAnswer::Crash);
            }
        }
    }

    let mut cex_summary: Option<String> = None;
    let rep_z3 = match &z3_ans {
        SolverAnswer::Sat(m) if replay_confirms(&ob.hypotheses, &ob.goal, m) => {
            cex_summary = Some(format!("{:?}", m.bindings));
            CoreReplay::Confirmed
        }
        _ => CoreReplay::NotConfirmed,
    };
    let rep_cvc5 = match &cvc5_ans {
        SolverAnswer::Sat(m) if replay_confirms(&ob.hypotheses, &ob.goal, m) => {
            if cex_summary.is_none() {
                cex_summary = Some(format!("{:?}", m.bindings));
            }
            CoreReplay::Confirmed
        }
        _ => CoreReplay::NotConfirmed,
    };

    let outcome = combine_dual_solver(
        &z3_ans.to_core(),
        &cvc5_ans.to_core(),
        Some(rep_z3),
        Some(rep_cvc5),
    );
    (outcome, cex_summary)
}

fn is_pc_dual_unreachable(pc: &Formula, timeout: Duration) -> bool {
    if *pc == Formula::False {
        return true;
    }
    if *pc == Formula::True {
        return false;
    }
    let ob = Obligation {
        label: "reachability".to_string(),
        kind: "Reachability".to_string(),
        hypotheses: vec![pc.clone()],
        goal: Formula::False,
        dbg_id: None,
        source_line: None,
    };
    let (out, _) = check_dual_obligation(&ob, timeout);
    out.is_proved()
}

fn resolve_line_hint(block_label: &str, hints: &HashMap<String, u32>) -> Option<u32> {
    if let Some(&line) = hints.get(block_label) {
        return Some(line);
    }
    let mut cur = block_label;
    loop {
        if let Some(stripped) = cur.strip_suffix(".unwind") {
            cur = stripped;
            if let Some(&line) = hints.get(cur) {
                return Some(line);
            }
            continue;
        }
        if let Some(dot) = cur.rfind('.') {
            let tail = &cur[dot + 1..];
            if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
                cur = &cur[..dot];
                if let Some(&line) = hints.get(cur) {
                    return Some(line);
                }
                continue;
            }
        }
        break;
    }
    None
}

fn sort_bit_width(sort: &Sort) -> u32 {
    match sort {
        Sort::Bool => 1,
        Sort::BitVec(w) => *w,
        Sort::Array(_, _) => 64,
    }
}

/// Embeds `(declare-const input (Array (_ BitVec 8) (_ BitVec 8)))` byte-equivalence
/// constraints before `(check-sat)` so SMT models bind both `input[i]` bytes and scalar symbols.
fn attach_symbolic_input_array(
    raw_smt: &str,
    params: &[ParamSpec],
    sym_vars: &[ParamSpec],
) -> String {
    let mut decls = String::from("(declare-const input (Array (_ BitVec 8) (_ BitVec 8)))\n");
    let mut byte_idx: u32 = 0;

    for spec in params.iter().chain(sym_vars.iter()) {
        if byte_idx >= 240 {
            break;
        }
        let ident = if spec
            .name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        {
            spec.name.clone()
        } else {
            format!("|{}|", spec.name)
        };
        if !raw_smt.contains(&spec.name) {
            let nbytes = spec.bit_width.div_ceil(8).max(1);
            byte_idx = byte_idx.saturating_add(nbytes);
            continue;
        }
        if spec.bit_width == 1 {
            let _ = writeln!(
                decls,
                "(assert (= {ident} (= (select input #x{byte_idx:02x}) #x01)))"
            );
            byte_idx += 1;
        } else if spec.bit_width % 8 == 0 && spec.bit_width <= 64 {
            let nbytes = spec.bit_width / 8;
            if byte_idx + nbytes <= 255 {
                let mut expr = format!("(select input #x{:02x})", byte_idx);
                for b in 1..nbytes {
                    let hi = format!("(select input #x{:02x})", byte_idx + b);
                    expr = format!("(concat {hi} {expr})");
                }
                let _ = writeln!(decls, "(assert (= {ident} {expr}))");
                byte_idx += nbytes;
            }
        }
    }

    // Injecting `(declare-const input (Array ...))` requires array theory support;
    // upgrade pure bit-vector logic (`QF_BV`) to `QF_AUFBV` so Z3 accepts `Array` sorts.
    let upgraded_smt = raw_smt.replace("(set-logic QF_BV)", "(set-logic QF_AUFBV)");
    let body = if let Some(pos) = upgraded_smt.find("(check-sat)") {
        format!("{}{decls}{}", &upgraded_smt[..pos], &upgraded_smt[pos..])
    } else {
        format!("{upgraded_smt}\n{decls}(check-sat)\n(get-model)\n")
    };
    format!("(set-option :produce-models true)\n{body}")
}

/// Builds the block-level verification map for `func_name` in `target_path` (`.ll` or `.c`).
pub async fn build_map(target_path: &str, func_name: &str, k: u32) -> Result<ProbareMap> {
    build_map_with_includes(target_path, func_name, k, &[], None).await
}

/// Builds the block-level verification map with optional C `-I` include directories
/// and writes `probare_map.json` into `out_dir` when provided.
pub async fn build_map_with_includes(
    target_path: &str,
    func_name: &str,
    k: u32,
    include_dirs: &[PathBuf],
    out_dir: Option<&Path>,
) -> Result<ProbareMap> {
    let target_str = target_path.to_string();
    let func_owned = func_name.to_string();
    let inc_owned = include_dirs.to_vec();
    let out_owned = out_dir.map(Path::to_path_buf);

    tokio::task::spawn_blocking(move || {
        build_map_sync(
            &target_str,
            &func_owned,
            k,
            &inc_owned,
            out_owned.as_deref(),
        )
    })
    .await
    .context("map builder worker panicked")?
}

fn build_map_sync(
    target_path: &str,
    func_name: &str,
    k: u32,
    include_dirs: &[PathBuf],
    out_dir: Option<&Path>,
) -> Result<ProbareMap> {
    if k == 0 {
        bail!("invalid unrolling bound K=0 for '{func_name}': K must be >= 1");
    }

    let resolved_ll = ensure_ll_file(Path::new(target_path), include_dirs, out_dir)?;
    let ir_source = fs::read_to_string(&resolved_ll)
        .with_context(|| format!("failed to read '{}'", resolved_ll.display()))?;

    let dbg_table = DebugInfoTable::parse(&ir_source);
    let line_hints = dbg_table.block_line_hints(&ir_source, func_name);

    let module = match parse_module(&ir_source) {
        Ok(m) => m,
        Err(_) => parse_module_lenient(&ir_source)
            .map_err(|e| anyhow::anyhow!("LLVM IR parse failed: {e}"))?,
    };

    let func = module
        .functions
        .iter()
        .find(|f| f.name == func_name)
        .ok_or_else(|| {
            let available: Vec<&str> = module.functions.iter().map(|f| f.name.as_str()).collect();
            anyhow::anyhow!(
                "function '{}' not found in '{}' (available: {:?})",
                func_name,
                resolved_ll.display(),
                available
            )
        })?;

    let (unrolled, effective_k) = if has_loop(func) {
        let mut try_k = u64::from(k);
        loop {
            let candidate = unroll_function(func, try_k)
                .map_err(|e| anyhow::anyhow!("loop unrolling failed for '{func_name}': {e}"))?;
            if candidate.blocks.len() <= NESTED_LOOP_SOFT_CAP || try_k <= 2 {
                break (candidate, try_k as u32);
            }
            try_k = (try_k / 2).max(2);
        }
    } else {
        (func.clone(), 1u32)
    };

    let lowered_cfg = lower_function_blocks(&unrolled, &module)
        .map_err(|e| anyhow::anyhow!("block CFG lowering failed for '{func_name}': {e}"))?;

    if lowered_cfg.blocks.len() > MAX_MAP_BLOCKS {
        tracing::warn!(
            function = func_name,
            blocks = lowered_cfg.blocks.len(),
            cap = MAX_MAP_BLOCKS,
            "function exceeded 1,000 basic blocks after unrolling; capping solver analysis at 1,000 and marking excess UNKNOWN"
        );
    }

    let timeout = Duration::from_secs(MAP_SOLVER_TIMEOUT_SECS);

    let params: Vec<ParamSpec> = lowered_cfg
        .params
        .iter()
        .map(|p| ParamSpec {
            name: p.name.clone(),
            bit_width: sort_bit_width(&p.sort),
        })
        .collect();

    let symbolic_vars: Vec<ParamSpec> = lowered_cfg
        .symbolic_vars
        .iter()
        .map(|p| ParamSpec {
            name: p.name.clone(),
            bit_width: sort_bit_width(&p.sort),
        })
        .collect();

    let mut blocks = Vec::with_capacity(lowered_cfg.blocks.len());
    let mut pruned_block_ids = Vec::new();
    let mut unknown_block_ids = Vec::new();
    let mut refuted_block_ids = Vec::new();

    for (idx, blk) in lowered_cfg.blocks.iter().enumerate() {
        let block_id = blk.block_index as u32;
        let line_hint = resolve_line_hint(&blk.name, &line_hints);
        let is_terminal = blk.successors.is_empty();

        // Cap check (> 1,000 blocks)
        if idx >= MAX_MAP_BLOCKS {
            unknown_block_ids.push(block_id);
            blocks.push(BlockVerdict {
                block_id,
                block_label: blk.name.clone(),
                func_name: func_name.to_string(),
                line_hint,
                verdict: VerdictStatus::Unknown,
                reason: "block_cap_exceeded".to_string(),
                is_terminal,
                path_constraint: None,
                counterexample: None,
                guard_description: blk.guard_description.clone(),
            });
            continue;
        }

        // Fast path: syntactically constant-false condition (`if (0)`) -> PROVED immediately
        if blk.entry_pc == Formula::False {
            pruned_block_ids.push(block_id);
            blocks.push(BlockVerdict {
                block_id,
                block_label: blk.name.clone(),
                func_name: func_name.to_string(),
                line_hint,
                verdict: VerdictStatus::Proved,
                reason: "constant_unreachable".to_string(),
                is_terminal,
                path_constraint: None,
                counterexample: None,
                guard_description: blk.guard_description.clone(),
            });
            continue;
        }

        // 1. Check block reachability under dual-solver consensus (`Z3` + `cvc5`).
        if is_pc_dual_unreachable(&blk.entry_pc, timeout) {
            pruned_block_ids.push(block_id);
            blocks.push(BlockVerdict {
                block_id,
                block_label: blk.name.clone(),
                func_name: func_name.to_string(),
                line_hint,
                verdict: VerdictStatus::Proved,
                reason: "dual_solver_unreachable".to_string(),
                is_terminal,
                path_constraint: None,
                counterexample: None,
                guard_description: blk.guard_description.clone(),
            });
            continue;
        }

        // 2. Evaluate all local safety obligations in this reachable block.
        let mut refuted_ob: Option<(&Obligation, String, Option<String>)> = None;
        let mut unproved_ob: Option<String> = None;

        for ob in &blk.obligations {
            let (outcome, cex) = check_dual_obligation(ob, timeout);
            if matches!(outcome, Outcome::RefutedConfirmed { .. } | Outcome::Refuted) {
                refuted_ob = Some((ob, format!("refuted:{}", ob.kind), cex));
                break;
            } else if !outcome.is_proved() && unproved_ob.is_none() {
                unproved_ob = Some(format!("{}:{}", outcome.code(), ob.kind));
            }
        }

        if let Some((bad_ob, reason, cex)) = refuted_ob {
            let mut conj = bad_ob.hypotheses.clone();
            conj.push(Formula::Not(Box::new(bad_ob.goal.clone())));
            let viol_formula = Formula::and(conj);
            let raw_smt = emit_probare_formula(&viol_formula);
            let smt = attach_symbolic_input_array(&raw_smt, &params, &symbolic_vars);
            let ob_line = bad_ob.source_line.or(line_hint);
            refuted_block_ids.push(block_id);
            blocks.push(BlockVerdict {
                block_id,
                block_label: blk.name.clone(),
                func_name: func_name.to_string(),
                line_hint: ob_line,
                verdict: VerdictStatus::Refuted,
                reason,
                is_terminal,
                path_constraint: Some(smt),
                counterexample: cex,
                guard_description: blk.guard_description.clone(),
            });
            continue;
        }

        // 3. Determine whether block has loop unwind cutoff, external FFI havoc, or unproved obligations.
        let unknown_reason = if blk.has_unwind {
            Some("loop_unwind_cutoff".to_string())
        } else if let Some(ref unmod) = blk.unmodeled_reason {
            Some(format!("external_call_havoc:{unmod}"))
        } else {
            unproved_ob
        };

        if let Some(reason) = unknown_reason {
            let raw_smt = emit_probare_formula(&blk.entry_pc);
            let smt = attach_symbolic_input_array(&raw_smt, &params, &symbolic_vars);
            unknown_block_ids.push(block_id);
            blocks.push(BlockVerdict {
                block_id,
                block_label: blk.name.clone(),
                func_name: func_name.to_string(),
                line_hint,
                verdict: VerdictStatus::Unknown,
                reason,
                is_terminal,
                path_constraint: Some(smt),
                counterexample: None,
                guard_description: blk.guard_description.clone(),
            });
        } else {
            pruned_block_ids.push(block_id);
            blocks.push(BlockVerdict {
                block_id,
                block_label: blk.name.clone(),
                func_name: func_name.to_string(),
                line_hint,
                verdict: VerdictStatus::Proved,
                reason: "dual_solver_proved_safe".to_string(),
                is_terminal,
                path_constraint: None,
                counterexample: None,
                guard_description: blk.guard_description.clone(),
            });
        }
    }

    let probare_map = ProbareMap {
        target_file: target_path.to_string(),
        resolved_ll_path: resolved_ll.display().to_string(),
        function: func_name.to_string(),
        k_bound: effective_k,
        params,
        symbolic_vars,
        total_blocks: blocks.len(),
        pruned_block_ids,
        unknown_block_ids,
        refuted_block_ids,
        blocks,
    };

    if let Some(dir) = out_dir {
        let json_path = dir.join("probare_map.json");
        let serialized = serde_json::to_string_pretty(&probare_map)
            .context("failed serializing probare_map.json")?;
        fs::write(&json_path, serialized)
            .with_context(|| format!("failed writing '{}'", json_path.display()))?;
    }

    Ok(probare_map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seeds::extract_input_array_bytes;

    #[test]
    fn test_attach_symbolic_input_array_upgrades_qf_bv_to_qf_aufbv() {
        let raw_smt = "(set-logic QF_BV)\n\
            (declare-fun f.magic () (_ BitVec 32))\n\
            (assert (= f.magic (_ bv1229996849 32)))\n\
            (check-sat)\n\
            (get-model)\n";
        let params = vec![ParamSpec {
            name: "f.magic".to_string(),
            bit_width: 32,
        }];
        let attached = attach_symbolic_input_array(raw_smt, &params, &[]);
        assert!(
            attached.contains("(set-logic QF_AUFBV)"),
            "must upgrade QF_BV to QF_AUFBV when injecting Array input:\n{attached}"
        );
        assert!(
            !attached.contains("(set-logic QF_BV)"),
            "stale QF_BV logic must not remain:\n{attached}"
        );
        assert!(attached.contains("(declare-const input (Array (_ BitVec 8) (_ BitVec 8)))"));

        // Verify `extract_input_array_bytes` also parses Z3 `(_ as-array k!0)` models cleanly.
        let z3_as_array = "sat\n(\n\
            (define-fun k!0 ((x!0 (_ BitVec 8))) (_ BitVec 8)\n\
              (ite (= x!0 #x00) #x31\n\
              (ite (= x!0 #x01) #x43\n\
              (ite (= x!0 #x02) #x50\n\
              (ite (= x!0 #x03) #x49 #x00)))))\n\
            (define-fun input () (Array (_ BitVec 8) (_ BitVec 8)) (_ as-array k!0))\n\
        )\n";
        let Some(bytes) = extract_input_array_bytes(z3_as_array) else {
            panic!("must extract as-array bytes");
        };
        assert_eq!(&bytes[0..4], &[0x31, 0x43, 0x50, 0x49]);
    }
}
