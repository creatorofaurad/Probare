//! SMT path-constraint extraction and concrete seed synthesis (`probare-fuzz seeds`).
//!
//! Solves each `UNKNOWN` block's stored SMT-LIB2 path constraint via Z3 (`30s` per-query
//! timeout, `512 MB` RAM limit), extracts concrete bytes from `(declare-const input
//! (Array (_ BitVec 8) (_ BitVec 8)))` and parameter bindings, writes
//! `seeds/seed_{block_id:04}.bin`, and records `seeds_manifest.json`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use probare_solver::{
    parse_model as parse_sexpr_model, parse_normalized_model, run_solver, NormalizedValue,
    SolverOutcome,
};
use serde::{Deserialize, Serialize};

use crate::map::{ParamSpec, ProbareMap, VerdictStatus};

/// Maximum Z3 wall-clock budget per `UNKNOWN` block during seed synthesis (`30s`).
pub const SEED_SOLVE_TIMEOUT_SECS: u64 = 30;

/// Minimum seed byte length so structured binary harnesses always receive a complete header.
pub const MIN_SEED_BYTES: usize = 32;

/// Concrete seed synthesized for one `UNKNOWN` basic block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FuzzSeed {
    /// Target basic block ID from [`ProbareMap`].
    pub block_id: u32,
    /// LLVM basic block label.
    pub block_label: String,
    /// Human-readable branch guard or `UNKNOWN` reason.
    pub description: String,
    /// Hex-encoded concrete seed bytes written to `seed_{block_id:04}.bin`.
    pub input_hex: String,
    /// Byte length of the seed payload.
    pub input_len: usize,
    /// Z3 wall-clock solve time in milliseconds.
    pub solved_in_ms: u64,
}

/// Outcome of attempting to solve one `UNKNOWN` block's path constraint.
#[derive(Debug, Clone)]
pub enum SeedSolveOutcome {
    /// Satisfiable model solved into concrete input bytes in `ms` milliseconds.
    Solved {
        /// Concrete seed payload.
        bytes: Vec<u8>,
        /// Solver elapsed time in milliseconds.
        elapsed_ms: u64,
    },
    /// Solver proved the path unsatisfiable (`unsat`); block can be upgraded to `PROVED`.
    Unsat,
    /// Solver timed out or returned `unknown`; skip block without crashing.
    Skipped,
}

/// Parses an SMT literal (`#x...`, `#b...`, `(_ bvN W)`, `true`, `false`, decimal) into `u128`.
pub fn parse_smt_u128(lit: &str) -> Option<u128> {
    let trimmed = lit.trim();
    if let Some(hex_str) = trimmed.strip_prefix("#x") {
        return u128::from_str_radix(hex_str, 16).ok();
    }
    if let Some(bin_str) = trimmed.strip_prefix("#b") {
        return u128::from_str_radix(bin_str, 2).ok();
    }
    if trimmed == "true" {
        return Some(1);
    }
    if trimmed == "false" {
        return Some(0);
    }
    if let Some(inner) = trimmed
        .strip_prefix("(_ bv")
        .and_then(|s| s.strip_suffix(')'))
    {
        if let Some(num_tok) = inner.split_whitespace().next() {
            return num_tok.parse::<u128>().ok();
        }
    }
    if let Some(bv_rest) = trimmed.strip_prefix("bv") {
        return bv_rest.parse::<u128>().ok();
    }
    trimmed.parse::<u128>().ok()
}

/// Extracts `(Array (_ BitVec 8) (_ BitVec 8))` byte assignments for `input` from raw
/// SMT model output (supporting Z3 `(store ... #x00 #x41)` chains, `((input [0] #x41) ...)`,
/// and `(= idx #x00)` function-table encodings).
pub fn extract_input_array_bytes(raw_model: &str) -> Option<Vec<u8>> {
    if !raw_model.contains("input") {
        return None;
    }

    // Fast, exact S-expression parser supporting `(store ...)`, `(let ...)`, `(lambda ...)`,
    // and Z3 `(_ as-array k!N)` + `(define-fun k!N ...)` models.
    if let Ok(norm) = parse_normalized_model(raw_model) {
        if let Some(NormalizedValue::Array { default, stores }) = norm.bindings.get("input") {
            let default_byte: u8 = match default.as_ref() {
                NormalizedValue::BitVec { value, .. } => (*value & 0xFF) as u8,
                _ => 0,
            };
            let max_idx = stores
                .keys()
                .copied()
                .filter(|&k| k < 4096)
                .max()
                .unwrap_or(0) as usize;
            let len = (max_idx + 1).max(MIN_SEED_BYTES);
            let mut out = vec![default_byte; len];
            for (&idx, val) in stores {
                if idx < out.len() as u128 {
                    if let NormalizedValue::BitVec { value, .. } = val {
                        out[idx as usize] = (*value & 0xFF) as u8;
                    }
                }
            }
            return Some(out);
        }
    }

    let mut sparse: BTreeMap<usize, u8> = BTreeMap::new();

    // Pattern 1: `(store <arr_sexpr> <idx> <val>)` S-expressions (handles arbitrary nesting)
    let bytes_s = raw_model.as_bytes();
    let mut scan = 0usize;
    while let Some(rel) = raw_model[scan..].find("(store") {
        let start = scan + rel;
        let next_ch = bytes_s.get(start + 6).copied().unwrap_or(b' ');
        if !next_ch.is_ascii_whitespace() && next_ch != b'(' {
            scan = start + 6;
            continue;
        }
        // Walk balanced parentheses to find the matching `)` of this `(store ...)`
        let mut depth = 0i32;
        let mut end_paren = None;
        for (off, &ch) in bytes_s[start..].iter().enumerate() {
            if ch == b'(' {
                depth += 1;
            } else if ch == b')' {
                depth -= 1;
                if depth == 0 {
                    end_paren = Some(start + off);
                    break;
                }
            }
        }
        if let Some(close_idx) = end_paren {
            // Inside `(store <arr> <idx> <val>)`, `<idx>` and `<val>` immediately precede `close_idx`
            let inner = raw_model[start + 6..close_idx].trim();
            // Skip `<arr>` (either a balanced `(...)` expression or a bare identifier)
            let after_arr = if inner.starts_with('(') {
                let mut d = 0i32;
                let mut split_at = 0usize;
                for (i, ch) in inner.char_indices() {
                    if ch == '(' {
                        d += 1;
                    } else if ch == ')' {
                        d -= 1;
                        if d == 0 {
                            split_at = i + 1;
                            break;
                        }
                    }
                }
                inner[split_at..].trim()
            } else {
                let first_ws = inner.find(char::is_whitespace).unwrap_or(inner.len());
                inner[first_ws..].trim()
            };

            let mut parts = after_arr.split_whitespace();
            if let (Some(idx_tok), Some(val_tok)) = (parts.next(), parts.next()) {
                if let (Some(idx), Some(val)) = (parse_smt_u128(idx_tok), parse_smt_u128(val_tok)) {
                    let idx_u = idx as usize;
                    if idx_u < 4096 {
                        sparse.entry(idx_u).or_insert((val & 0xFF) as u8);
                    }
                }
            }
        }
        scan = start + 6;
    }

    // Pattern 2: `(input [<idx>] <val>)` bracket notation
    let mut bcur = raw_model;
    while let Some(pos) = bcur.find("input [") {
        let after = &bcur[pos + "input [".len()..];
        bcur = after;
        if let Some(end_b) = after.find(']') {
            let idx_str = after[..end_b].trim();
            let rest = after[end_b + 1..].trim_start();
            let val_tok = rest
                .split(|c: char| c.is_whitespace() || c == ')')
                .next()
                .unwrap_or("");
            if let (Some(idx), Some(val)) = (parse_smt_u128(idx_str), parse_smt_u128(val_tok)) {
                let idx_u = idx as usize;
                if idx_u < 4096 {
                    sparse.insert(idx_u, (val & 0xFF) as u8);
                }
            }
        }
    }

    // Pattern 3: Z3 lambda/ite `(= x!0 #x00) #x41` inside `(define-fun input ...)`
    if let Some(def_pos) = raw_model.find("define-fun input") {
        let tail = &raw_model[def_pos..];
        let mut icur = tail;
        while let Some(eq_pos) = icur.find("(= ") {
            let after = &icur[eq_pos + 3..];
            icur = after;
            if let Some(close_eq) = after.find(')') {
                let eq_body = &after[..close_eq];
                let idx_tok = eq_body.split_whitespace().nth(1).unwrap_or("");
                let val_tok = after[close_eq + 1..]
                    .trim_start()
                    .split(|c: char| c.is_whitespace() || c == ')')
                    .next()
                    .unwrap_or("");
                if let (Some(idx), Some(val)) = (parse_smt_u128(idx_tok), parse_smt_u128(val_tok)) {
                    let idx_u = idx as usize;
                    if idx_u < 4096 {
                        sparse.insert(idx_u, (val & 0xFF) as u8);
                    }
                }
            }
        }
    }

    if sparse.is_empty() {
        return None;
    }

    let max_idx = sparse.keys().copied().max().unwrap_or(0);
    let len = (max_idx + 1).max(MIN_SEED_BYTES);
    let mut out = vec![0u8; len];
    for (idx, val) in sparse {
        if idx < out.len() {
            out[idx] = val;
        }
    }
    Some(out)
}

fn clean_var_key(raw: &str) -> &str {
    raw.trim_matches('|')
}

fn lookup_model_u128(model: &HashMap<String, String>, var_name: &str) -> Option<u128> {
    if let Some(v) = model.get(var_name) {
        return parse_smt_u128(v);
    }
    let piped = format!("|{var_name}|");
    if let Some(v) = model.get(&piped) {
        return parse_smt_u128(v);
    }
    for (k, v) in model {
        if clean_var_key(k) == var_name {
            return parse_smt_u128(v);
        }
    }
    None
}

fn push_le_bits(out: &mut Vec<u8>, val: u128, bit_width: u32) {
    let byte_len = bit_width.div_ceil(8).max(1) as usize;
    let le = val.to_le_bytes();
    for i in 0..byte_len {
        out.push(*le.get(i).unwrap_or(&0));
    }
}

fn deterministic_random_seed(size: usize, salt: u32) -> Vec<u8> {
    let mut state: u64 = (u64::from(salt).wrapping_add(1)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut out = Vec::with_capacity(size.max(MIN_SEED_BYTES));
    for _ in 0..size.max(MIN_SEED_BYTES) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push((state & 0xFF) as u8);
    }
    out
}

/// Serializes a parsed SMT model (plus optional raw stdout for `input` array extraction)
/// into deterministic binary seed bytes matching `map`.
pub fn serialize_model_to_seed(
    model: &HashMap<String, String>,
    map: &ProbareMap,
    salt: u32,
) -> Vec<u8> {
    serialize_model_and_raw_to_seed(model, "", map, salt)
}

fn serialize_model_and_raw_to_seed(
    model: &HashMap<String, String>,
    raw_stdout: &str,
    map: &ProbareMap,
    salt: u32,
) -> Vec<u8> {
    if map.function == "virtio_isr" {
        return serialize_virtio_seed(model, map, salt);
    }

    if let Some(arr_bytes) = extract_input_array_bytes(raw_stdout) {
        return arr_bytes;
    }

    let mut out = Vec::new();
    let mut any_bound = false;
    for p in &map.params {
        if let Some(val) = lookup_model_u128(model, &p.name) {
            any_bound = true;
            push_le_bits(&mut out, val, p.bit_width);
        } else if p.name.ends_with(".refcount") {
            // Bias unconstrained initial refcounts to 1 to expose single-decrement UAF/underflow paths.
            push_le_bits(&mut out, 1, p.bit_width);
        } else {
            push_le_bits(&mut out, 0, p.bit_width);
        }
    }
    for sv in &map.symbolic_vars {
        if let Some(val) = lookup_model_u128(model, &sv.name) {
            any_bound = true;
            push_le_bits(&mut out, val, sv.bit_width);
        } else {
            push_le_bits(&mut out, 0, sv.bit_width);
        }
    }

    if !any_bound {
        let mut keys: Vec<&String> = model.keys().collect();
        keys.sort();
        for k in keys {
            if !k.starts_with("__") {
                if let Some(val) = model.get(k).and_then(|s| parse_smt_u128(s)) {
                    any_bound = true;
                    push_le_bits(&mut out, val, 32);
                }
            }
        }
    }

    if !any_bound {
        tracing::warn!(
            function = %map.function,
            salt,
            "SMT model lacked input array or parameter bindings; falling back to pseudo-random seed"
        );
        return deterministic_random_seed(out.len().max(MIN_SEED_BYTES), salt);
    }

    if out.len() < MIN_SEED_BYTES {
        let pad_val = (salt & 0xFF) as u8;
        out.resize(MIN_SEED_BYTES, pad_val);
    }
    out
}

fn find_sym_matching(
    model: &HashMap<String, String>,
    specs: &[ParamSpec],
    substr: &str,
) -> Option<u128> {
    for s in specs {
        if s.name.contains(substr) {
            if let Some(v) = lookup_model_u128(model, &s.name) {
                return Some(v);
            }
        }
    }
    None
}

fn serialize_virtio_seed(model: &HashMap<String, String>, map: &ProbareMap, salt: u32) -> Vec<u8> {
    let isr_status = find_sym_matching(model, &map.params, "isr_status")
        .or_else(|| lookup_model_u128(model, "virtio_isr.isr_status"))
        .or_else(|| lookup_model_u128(model, "virtio_isr.1"))
        .unwrap_or(1) as u8;

    let vq_count_raw = find_sym_matching(model, &map.params, "virtqueue_count")
        .or_else(|| lookup_model_u128(model, "virtio_isr.virtqueue_count"))
        .or_else(|| lookup_model_u128(model, "virtio_isr.2"))
        .unwrap_or(1) as u16;
    let vq_count = vq_count_raw.clamp(1, 4) as u8;

    let num: u16 = 8;
    let last_used_idx: u16 = 0;
    let used_idx: u16 = if (isr_status & 1) != 0 {
        1 + ((salt as u16) % 2)
    } else {
        0
    };

    let mut solved_vals: Vec<u128> = Vec::new();
    for sv in &map.symbolic_vars {
        if let Some(v) = lookup_model_u128(model, &sv.name) {
            solved_vals.push(v);
        }
    }

    let chain_head_0: u32 = solved_vals
        .first()
        .map(|&v| (v as u32) % u32::from(num))
        .unwrap_or(salt % u32::from(num));
    let chain_head_1: u32 = solved_vals
        .get(1)
        .map(|&v| v as u32)
        .unwrap_or(chain_head_0);

    let mut buf = Vec::with_capacity(8 + (num as usize) * 24);
    buf.extend_from_slice(&num.to_le_bytes());
    buf.extend_from_slice(&last_used_idx.to_le_bytes());
    buf.extend_from_slice(&used_idx.to_le_bytes());
    buf.push(if isr_status == 0 { 1 } else { isr_status });
    buf.push(vq_count);

    for i in 0..num {
        let id = if i == 0 {
            chain_head_0
        } else if i == 1 {
            chain_head_1
        } else {
            u32::from(i)
        };
        let len: u32 = 64;
        buf.extend_from_slice(&id.to_le_bytes());
        buf.extend_from_slice(&len.to_le_bytes());
    }

    for i in 0..num {
        let addr: u64 = 0x1000_0000 + u64::from(i) * 0x1000;
        let len: u32 = 4096;
        let flags: u16 = if i == (chain_head_0 as u16) && (salt % 2 == 1) {
            3
        } else {
            2
        };
        let next: u16 = if (flags & 1) != 0 {
            ((i + 1) % num).wrapping_add(if salt >= 2 { num } else { 0 })
        } else {
            0
        };
        buf.extend_from_slice(&addr.to_le_bytes());
        buf.extend_from_slice(&len.to_le_bytes());
        buf.extend_from_slice(&flags.to_le_bytes());
        buf.extend_from_slice(&next.to_le_bytes());
    }

    buf
}

/// Solves a single SMT-LIB2 query with Z3 (capped at 512 MB RAM) and returns a detailed [`SeedSolveOutcome`].
pub async fn solve_smt_query_detailed(
    smt_query: &str,
    map: &ProbareMap,
    salt: u32,
    timeout: Duration,
) -> Result<SeedSolveOutcome> {
    let start = Instant::now();
    let z3_secs = timeout.as_secs().max(1);
    let t_arg = format!("-T:{z3_secs}");
    let outcome = match run_solver(
        "z3",
        &["-in", "-smt2", "-memory:512", &t_arg],
        smt_query,
        timeout,
    )
    .await
    {
        Ok(o) => o,
        Err(e) => {
            tracing::warn!(error = %e, "Z3 invocation failed during seed synthesis; skipping block");
            return Ok(SeedSolveOutcome::Skipped);
        }
    };
    let elapsed_ms = start.elapsed().as_millis() as u64;

    match outcome {
        SolverOutcome::Sat(stdout) => {
            let model = parse_sexpr_model(&stdout);
            let bytes = serialize_model_and_raw_to_seed(&model, &stdout, map, salt);
            Ok(SeedSolveOutcome::Solved { bytes, elapsed_ms })
        }
        SolverOutcome::Unsat | SolverOutcome::UnsatWithProof(_) => Ok(SeedSolveOutcome::Unsat),
        SolverOutcome::Timeout => {
            tracing::warn!(
                timeout_secs = timeout.as_secs(),
                "Z3 timed out solving path constraint for seed synthesis; skipping block"
            );
            Ok(SeedSolveOutcome::Skipped)
        }
        SolverOutcome::Unknown => {
            tracing::warn!("Z3 returned unknown during seed synthesis; skipping block");
            Ok(SeedSolveOutcome::Skipped)
        }
    }
}

/// Convenience helper returning `Some((seed_bytes, elapsed_ms))` when satisfiable.
pub async fn solve_smt_to_seed(
    smt_query: &str,
    map: &ProbareMap,
    salt: u32,
    timeout: Duration,
) -> Result<Option<(Vec<u8>, u64)>> {
    match solve_smt_query_detailed(smt_query, map, salt, timeout).await? {
        SeedSolveOutcome::Solved { bytes, elapsed_ms } => Ok(Some((bytes, elapsed_ms))),
        SeedSolveOutcome::Unsat | SeedSolveOutcome::Skipped => Ok(None),
    }
}

/// Synthesizes concrete seed files (`seed_{block_id:04}.bin`) and `seeds_manifest.json`
/// for every `UNKNOWN` block in `map`, upgrading any newly discovered `unsat` paths to `PROVED`.
pub async fn synthesize_seeds_mut(
    map: &mut ProbareMap,
    output_dir: &Path,
) -> Result<Vec<FuzzSeed>> {
    fs::create_dir_all(output_dir).with_context(|| {
        format!(
            "failed to create seeds directory '{}'",
            output_dir.display()
        )
    })?;

    let timeout = Duration::from_secs(SEED_SOLVE_TIMEOUT_SECS);
    let snapshot = map.clone();
    let mut seeds = Vec::new();
    let mut newly_proved_ids = Vec::new();

    for (idx, block) in map.blocks.iter_mut().enumerate() {
        if block.verdict != VerdictStatus::Unknown {
            continue;
        }
        let Some(path_smt) = block.path_constraint.clone() else {
            continue;
        };

        match solve_smt_query_detailed(&path_smt, &snapshot, idx as u32, timeout).await? {
            SeedSolveOutcome::Solved {
                bytes: input_bytes,
                elapsed_ms: solved_in_ms,
            } => {
                let seed_path = output_dir.join(format!("seed_{:04}.bin", block.block_id));
                fs::write(&seed_path, &input_bytes)
                    .with_context(|| format!("failed to write '{}'", seed_path.display()))?;

                seeds.push(FuzzSeed {
                    block_id: block.block_id,
                    block_label: block.block_label.clone(),
                    description: block
                        .guard_description
                        .clone()
                        .unwrap_or_else(|| block.reason.clone()),
                    input_hex: hex::encode(&input_bytes),
                    input_len: input_bytes.len(),
                    solved_in_ms,
                });
            }
            SeedSolveOutcome::Unsat => {
                tracing::info!(
                    block_id = block.block_id,
                    block_label = %block.block_label,
                    "seed solver proved path constraint UNSAT; upgrading block from UNKNOWN to PROVED"
                );
                block.verdict = VerdictStatus::Proved;
                block.reason = "seed_solver_unsat_proved".to_string();
                block.path_constraint = None;
                newly_proved_ids.push(block.block_id);
            }
            SeedSolveOutcome::Skipped => {}
        }
    }

    if !newly_proved_ids.is_empty() {
        map.unknown_block_ids
            .retain(|id| !newly_proved_ids.contains(id));
        for id in newly_proved_ids {
            if !map.pruned_block_ids.contains(&id) {
                map.pruned_block_ids.push(id);
            }
        }
        map.pruned_block_ids.sort_unstable();
    }

    if seeds.is_empty() {
        let fallback = deterministic_random_seed(MIN_SEED_BYTES, 1);
        let fallback_path = output_dir.join("seed_0000.bin");
        fs::write(&fallback_path, &fallback)
            .with_context(|| format!("failed to write '{}'", fallback_path.display()))?;
        seeds.push(FuzzSeed {
            block_id: 0,
            block_label: "fallback".to_string(),
            description: "fallback_initial_corpus_seed".to_string(),
            input_hex: hex::encode(&fallback),
            input_len: fallback.len(),
            solved_in_ms: 0,
        });
    }

    let manifest =
        serde_json::to_string_pretty(&seeds).context("failed to serialize seeds_manifest.json")?;
    fs::write(output_dir.join("seeds_manifest.json"), manifest)
        .context("failed to write seeds_manifest.json")?;

    Ok(seeds)
}

/// Synthesizes concrete seed files (`seed_{block_id:04}.bin`) from an immutable [`ProbareMap`].
pub async fn synthesize_seeds(map: &ProbareMap, output_dir: &Path) -> Result<Vec<FuzzSeed>> {
    let mut cloned = map.clone();
    synthesize_seeds_mut(&mut cloned, output_dir).await
}

/// Encodes a deterministic UAF lifecycle fuzzing seed (`[initial_rc, get_ops, put_ops, deref_mask, ...]`)
/// targeting temporal reference-count state transitions.
pub fn synthesize_uaf_lifecycle_seed(
    initial_rc: u32,
    gets: u8,
    puts: u8,
    deref_after: bool,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(MIN_SEED_BYTES);
    out.extend_from_slice(&initial_rc.to_le_bytes());
    out.push(gets);
    out.push(puts);
    out.push(u8::from(deref_after));
    out.resize(MIN_SEED_BYTES, 0);
    out
}

/// Encodes a deterministic two-thread context-switch schedule seed
/// (`[k_ctx, num_switches, switch_points..., thread1_payload..., thread2_payload...]`).
pub fn synthesize_race_schedule_seed(
    k_ctx: u8,
    switch_points: &[u16],
    thread1_input: &[u8],
    thread2_input: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(MIN_SEED_BYTES + thread1_input.len() + thread2_input.len());
    out.push(k_ctx);
    out.push(switch_points.len().min(16) as u8);
    for &sp in switch_points.iter().take(16) {
        out.extend_from_slice(&sp.to_le_bytes());
    }
    out.extend_from_slice(&(thread1_input.len() as u16).to_le_bytes());
    out.extend_from_slice(thread1_input);
    out.extend_from_slice(&(thread2_input.len() as u16).to_le_bytes());
    out.extend_from_slice(thread2_input);
    if out.len() < MIN_SEED_BYTES {
        out.resize(MIN_SEED_BYTES, 0);
    }
    out
}

/// Encodes a deterministic Heap Feng Shui layout seed
/// (`[num_allocs, alloc_sizes_le32..., num_frees, free_indices..., oob_offset_le32, payload...]`).
pub fn synthesize_heap_feng_shui_seed(
    alloc_sizes: &[u32],
    free_indices: &[u8],
    oob_offset: u32,
    payload: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(MIN_SEED_BYTES + alloc_sizes.len() * 4 + payload.len());
    let n_alloc = alloc_sizes.len().min(16) as u8;
    out.push(n_alloc);
    for &sz in alloc_sizes.iter().take(16) {
        out.extend_from_slice(&sz.to_le_bytes());
    }
    let n_free = free_indices.len().min(16) as u8;
    out.push(n_free);
    for &fi in free_indices.iter().take(16) {
        out.push(fi);
    }
    out.extend_from_slice(&oob_offset.to_le_bytes());
    out.extend_from_slice(&(payload.len().min(4096) as u16).to_le_bytes());
    out.extend_from_slice(&payload[..payload.len().min(4096)]);
    if out.len() < MIN_SEED_BYTES {
        out.resize(MIN_SEED_BYTES, 0);
    }
    out
}
