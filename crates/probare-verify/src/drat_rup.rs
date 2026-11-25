//! Mathematically sound pure-Rust DRAT (RUP + RAT) and Alethe propositional resolution
//! proof checkers inside the air-gapped `probare-verify` TCB.
//!
//! Unlike syntactic validators, every derived clause MUST be logically entailed via
//! Reverse Unit Propagation (RUP), Resolution Asymmetric Tautology (RAT), or exact
//! complementary-pivot binary resolution. Any forged, circular, or non-entailed step
//! is unconditionally rejected.

use std::collections::{BTreeMap, BTreeSet};

use crate::refine_check::CheckResult;

/// A clause represented as sorted unique non-zero DIMACS integer literals (`+v` / `-v`).
type Clause = Vec<i32>;

fn canonicalize_clause(mut lits: Vec<i32>) -> Option<Clause> {
    lits.sort_unstable();
    lits.dedup();
    // Tautology check: contains both +v and -v.
    for &lit in &lits {
        if let Some(neg) = lit.checked_neg() {
            if lits.binary_search(&neg).is_ok() {
                return None;
            }
        }
    }
    Some(lits)
}

/// Parses a DIMACS CNF problem (`p cnf <vars> <clauses>`) into active clauses.
pub fn parse_dimacs_cnf(cnf: &str) -> Result<Vec<Clause>, String> {
    let mut clauses = Vec::new();
    let mut current = Vec::new();
    for raw_line in cnf.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('c') || line.starts_with('p') || line.starts_with('%')
        {
            continue;
        }
        for tok in line.split_whitespace() {
            let lit: i32 = tok
                .parse()
                .map_err(|_| format!("invalid DIMACS literal '{tok}'"))?;
            if lit == i32::MIN {
                return Err("invalid DIMACS literal i32::MIN (negation overflow)".into());
            }
            if lit == 0 {
                if let Some(c) = canonicalize_clause(std::mem::take(&mut current)) {
                    clauses.push(c);
                }
            } else {
                current.push(lit);
            }
        }
    }
    if !current.is_empty() {
        return Err("unterminated DIMACS clause (missing trailing 0)".into());
    }
    Ok(clauses)
}

/// Evaluates whether `candidate` is a Reverse Unit Propagation (RUP) clause under `db`:
/// negating every literal in `candidate` and running Boolean Constraint Propagation (BCP)
/// must derive an empty-clause conflict.
fn is_rup(db: &[Clause], candidate: &[i32]) -> bool {
    let mut assign: BTreeMap<u32, bool> = BTreeMap::new();
    let mut trail: Vec<i32> = Vec::new();

    // Assume negation of every literal in `candidate`.
    for &lit in candidate {
        let Some(neg) = lit.checked_neg() else {
            return false;
        };
        let var = neg.unsigned_abs();
        let val = neg > 0;
        if let Some(&existing) = assign.get(&var) {
            if existing != val {
                return true; // Contradictory candidate (tautology) is trivially RUP.
            }
        } else {
            assign.insert(var, val);
            trail.push(neg);
        }
    }

    // Fixed-point unit propagation over active clause database.
    loop {
        let mut propagated = false;
        for clause in db {
            let mut satisfied = false;
            let mut unassigned_lit: Option<i32> = None;
            let mut unassigned_count = 0usize;

            for &lit in clause {
                let var = lit.unsigned_abs();
                match assign.get(&var) {
                    Some(&val) => {
                        if val == (lit > 0) {
                            satisfied = true;
                            break;
                        }
                    }
                    None => {
                        unassigned_lit = Some(lit);
                        unassigned_count += 1;
                    }
                }
            }

            if satisfied {
                continue;
            }
            if unassigned_count == 0 {
                // Conflict derived: empty clause under negated candidate => RUP valid!
                return true;
            }
            if unassigned_count == 1 {
                if let Some(unit) = unassigned_lit {
                    let var = unit.unsigned_abs();
                    let val = unit > 0;
                    if let Some(&existing) = assign.get(&var) {
                        if existing != val {
                            return true;
                        }
                    } else {
                        assign.insert(var, val);
                        trail.push(unit);
                        propagated = true;
                    }
                }
            }
        }
        if !propagated {
            break;
        }
    }

    false
}

/// Checks whether `candidate` is a valid Resolution Asymmetric Tautology (RAT) on its
/// first literal `pivot = candidate[0]` with respect to active database `db`.
fn is_rat(db: &[Clause], candidate: &[i32]) -> bool {
    let Some(&pivot) = candidate.first() else {
        return is_rup(db, candidate);
    };
    let Some(neg_pivot) = pivot.checked_neg() else {
        return false;
    };
    for clause in db {
        if clause.binary_search(&neg_pivot).is_ok() {
            // Form resolvent: candidate U (clause \ {-pivot}).
            let mut resolvent: Vec<i32> = candidate.to_vec();
            for &lit in clause {
                if lit != neg_pivot {
                    resolvent.push(lit);
                }
            }
            if let Some(canon) = canonicalize_clause(resolvent) {
                if !is_rup(db, &canon) {
                    return false;
                }
            }
        }
    }
    true
}

/// Independently verifies a DRAT unsatisfiability proof against a DIMACS CNF formula.
///
/// Soundness invariant: returns [`CheckResult::Valid`] **iff** every added clause is
/// mathematically entailed via RUP or RAT from the original CNF + prior active clauses,
/// and the proof derives the empty clause (`0`).
pub fn verify_drat_cnf(cnf_dimacs: &str, drat_proof: &str) -> CheckResult {
    let mut db = match parse_dimacs_cnf(cnf_dimacs) {
        Ok(c) => c,
        Err(why) => return CheckResult::Invalid { why },
    };

    // If CNF already contains an empty clause, unsatisfiability holds trivially.
    let mut derived_empty = db.iter().any(|c| c.is_empty());

    for (line_idx, raw_line) in drat_proof.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('c') {
            continue;
        }
        let mut tokens = line.split_whitespace();
        let Some(first) = tokens.next() else {
            continue;
        };
        let is_delete = first == "d";
        let mut lits = Vec::new();
        let mut terminated = false;

        let iter: Vec<&str> = if is_delete {
            tokens.collect()
        } else {
            std::iter::once(first).chain(tokens).collect()
        };

        for tok in iter {
            let lit: i32 = match tok.parse() {
                Ok(v) if v != i32::MIN => v,
                _ => {
                    return CheckResult::Invalid {
                        why: format!("DRAT line {}: invalid literal '{tok}'", line_idx + 1),
                    };
                }
            };
            if lit == 0 {
                terminated = true;
                break;
            }
            lits.push(lit);
        }

        if !terminated {
            return CheckResult::Invalid {
                why: format!("DRAT line {}: missing terminating 0", line_idx + 1),
            };
        }

        if is_delete {
            if let Some(canon) = canonicalize_clause(lits) {
                if let Some(pos) = db.iter().position(|c| c == &canon) {
                    db.swap_remove(pos);
                }
            }
            continue;
        }

        // Preserve original first literal for RAT pivot check before canonicalizing.
        let pivot_order = lits.clone();
        let Some(canon) = canonicalize_clause(lits) else {
            // Tautological clause addition is logically redundant; ignore safely.
            continue;
        };

        if !is_rup(&db, &canon) && !is_rat(&db, &pivot_order) {
            return CheckResult::Invalid {
                why: format!(
                    "DRAT soundness failure at line {}: clause {:?} is neither RUP nor RAT",
                    line_idx + 1,
                    canon
                ),
            };
        }

        if canon.is_empty() {
            derived_empty = true;
            break;
        }
        db.push(canon);
    }

    if !derived_empty {
        return CheckResult::Invalid {
            why: "DRAT proof did not derive the empty clause (UNSAT unproven)".into(),
        };
    }
    CheckResult::Valid
}

/// Parses an Alethe clause S-expression `(cl l1 l2 ...)` into signed literal strings.
fn parse_alethe_clause(cl_inner: &str) -> Result<BTreeSet<String>, String> {
    let mut lits = BTreeSet::new();
    let bytes = cl_inner.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'(' {
            let start = i;
            let mut depth = 0i32;
            while i < bytes.len() {
                if bytes[i] == b'(' {
                    depth += 1;
                } else if bytes[i] == b')' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            if depth != 0 {
                return Err("unbalanced parenthesis inside Alethe clause".into());
            }
            lits.insert(cl_inner[start..i].trim().to_string());
        } else if bytes[i] == b')' {
            return Err("unexpected closing parenthesis inside Alethe clause".into());
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && bytes[i] != b'('
                && bytes[i] != b')'
            {
                i += 1;
            }
            if i == start {
                return Err("malformed token inside Alethe clause".into());
            }
            lits.insert(cl_inner[start..i].to_string());
        }
    }
    Ok(lits)
}

fn negate_lit(lit: &str) -> String {
    if let Some(inner) = lit
        .strip_prefix("(not ")
        .and_then(|s| s.strip_suffix(')'))
    {
        inner.trim().to_string()
    } else {
        format!("(not {lit})")
    }
}

/// Checks binary resolution soundness: `target == (p1 \ {pivot}) U (p2 \ {~pivot})`.
fn is_valid_binary_resolution(
    p1: &BTreeSet<String>,
    p2: &BTreeSet<String>,
    target: &BTreeSet<String>,
) -> bool {
    for lit in p1 {
        let neg = negate_lit(lit);
        if p2.contains(&neg) {
            let mut resolvent = BTreeSet::new();
            for a in p1 {
                if a != lit {
                    resolvent.insert(a.clone());
                }
            }
            for b in p2 {
                if b != &neg {
                    resolvent.insert(b.clone());
                }
            }
            if &resolvent == target {
                return true;
            }
        }
    }
    false
}

/// Checks that `line` is a single balanced top-level S-expression `(...)`.
fn is_single_balanced_sexpr(line: &str) -> bool {
    let bytes = line.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'(' || bytes[bytes.len() - 1] != b')' {
        return false;
    }
    let mut depth = 0i32;
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth -= 1;
            if depth < 0 || (depth == 0 && idx + 1 != bytes.len()) {
                return false;
            }
        }
    }
    depth == 0
}

/// Mathematically verifies an Alethe propositional resolution proof certificate.
///
/// Supported commands:
/// - `(assume <id> <lit_or_cl>)`
/// - `(step <id> (cl <lits...>) :rule resolution :premises (<p1> <p2> ...))`
///
/// Every `:rule resolution` step is checked by exact complementary-literal resolution
/// chaining over its declared `:premises`, and the proof MUST derive the empty clause `(cl)`.
pub fn verify_alethe_resolution(cert: &str) -> CheckResult {
    let mut clauses: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut derived_empty = false;

    for (line_idx, raw) in cert.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if !is_single_balanced_sexpr(line) {
            return CheckResult::Invalid {
                why: format!("Alethe line {}: unbalanced or multi-command S-expression", line_idx + 1),
            };
        }
        if let Some(rest) = line.strip_prefix("(assume ").and_then(|s| s.strip_suffix(')')) {
            let mut parts = rest.splitn(2, char::is_whitespace);
            let Some(id) = parts.next() else {
                return CheckResult::Invalid {
                    why: format!("Alethe line {}: missing assume id", line_idx + 1),
                };
            };
            let body = parts.next().unwrap_or("").trim();
            let cl_set = if let Some(inner) =
                body.strip_prefix("(cl").and_then(|s| s.strip_suffix(')'))
            {
                match parse_alethe_clause(inner.trim()) {
                    Ok(s) => s,
                    Err(why) => return CheckResult::Invalid { why },
                }
            } else {
                let mut s = BTreeSet::new();
                if !body.is_empty() {
                    s.insert(body.to_string());
                }
                s
            };
            clauses.insert(id.to_string(), cl_set);
            continue;
        }

        if let Some(rest) = line.strip_prefix("(step ").and_then(|s| s.strip_suffix(')')) {
            let Some((id, after_id)) = rest.split_once(char::is_whitespace) else {
                return CheckResult::Invalid {
                    why: format!("Alethe line {}: malformed step", line_idx + 1),
                };
            };
            let after_id = after_id.trim();
            let Some(cl_start) = after_id.find("(cl") else {
                return CheckResult::Invalid {
                    why: format!("Alethe line {}: missing (cl ...)", line_idx + 1),
                };
            };
            // Match balanced `(cl ...)` block.
            let sub = &after_id[cl_start..];
            let mut depth = 0i32;
            let mut cl_end = None;
            for (pos, b) in sub.bytes().enumerate() {
                if b == b'(' {
                    depth += 1;
                } else if b == b')' {
                    depth -= 1;
                    if depth == 0 {
                        cl_end = Some(pos);
                        break;
                    }
                }
            }
            let Some(end_idx) = cl_end else {
                return CheckResult::Invalid {
                    why: format!("Alethe line {}: unbalanced (cl ...)", line_idx + 1),
                };
            };
            let cl_inner = sub[3..end_idx].trim();
            let target = match parse_alethe_clause(cl_inner) {
                Ok(s) => s,
                Err(why) => return CheckResult::Invalid { why },
            };
            let tail = sub[end_idx + 1..].trim();
            if !tail.contains(":rule resolution") {
                return CheckResult::Invalid {
                    why: format!(
                        "Alethe line {}: unsupported or missing :rule resolution",
                        line_idx + 1
                    ),
                };
            }
            let Some(prem_pos) = tail.find(":premises") else {
                return CheckResult::Invalid {
                    why: format!(
                        "Alethe line {}: resolution step missing :premises",
                        line_idx + 1
                    ),
                };
            };
            let prem_tail = tail[prem_pos + ":premises".len()..].trim();
            let Some(prem_inner) = prem_tail
                .strip_prefix('(')
                .and_then(|s| s.split(')').next())
            else {
                return CheckResult::Invalid {
                    why: format!("Alethe line {}: malformed :premises list", line_idx + 1),
                };
            };
            let prem_ids: Vec<&str> = prem_inner.split_whitespace().collect();
            if prem_ids.len() != 2 {
                return CheckResult::Invalid {
                    why: format!(
                        "Alethe line {}: binary resolution requires exactly 2 premises, got {}",
                        line_idx + 1,
                        prem_ids.len()
                    ),
                };
            }
            let (Some(p1), Some(p2)) = (clauses.get(prem_ids[0]), clauses.get(prem_ids[1])) else {
                return CheckResult::Invalid {
                    why: format!(
                        "Alethe line {}: unknown premise reference {:?}",
                        line_idx + 1,
                        prem_ids
                    ),
                };
            };
            if !is_valid_binary_resolution(p1, p2, &target) {
                return CheckResult::Invalid {
                    why: format!(
                        "Alethe soundness failure at line {}: step {id} is not a valid resolvent of {:?} and {:?}",
                        line_idx + 1,
                        prem_ids[0],
                        prem_ids[1]
                    ),
                };
            }
            if target.is_empty() {
                derived_empty = true;
            }
            clauses.insert(id.to_string(), target);
            continue;
        }

        return CheckResult::Invalid {
            why: format!("Alethe line {}: unrecognized command", line_idx + 1),
        };
    }

    if !derived_empty {
        return CheckResult::Invalid {
            why: "Alethe proof did not derive empty clause (cl)".into(),
        };
    }
    CheckResult::Valid
}
