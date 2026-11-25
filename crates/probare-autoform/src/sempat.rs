//! Semantic patterns: SpectreV1, SpectreV2, Meltdown.
//! Each hit is a *candidate* obligation backed by an SMT query for Pantheon discharge.

use crate::policy::PolicyAst;

/// A side-channel vulnerability scan pattern.
#[derive(Debug, Clone)]
pub struct SemPattern {
    /// Pattern name matching the policy toggle.
    pub name: &'static str,
    /// Exact SMT-LIB2 IR-pattern query.
    pub query: &'static str,
}

/// The normative side-channel pattern table.
pub const PATTERNS: &[SemPattern] = &[
    SemPattern {
        name: "SpectreV1",
        query: "(exists ((i (_ BitVec 64))) (and (load attacker_index i) (store shared_cache) (not (or lfence sfence clflush))))",
    },
    SemPattern {
        name: "SpectreV2",
        query: "(exists ((b (_ BitVec 64))) (and (branch_history_dependent_load b) (not retpoline)))",
    },
    SemPattern {
        name: "Meltdown",
        query: "(exists ((a (_ BitVec 64))) (and (store_load_bypass a) (not serialize)))",
    },
];

/// Scan a function against enabled side-channel patterns; return candidate matches.
pub fn scan(src: &str, pol: &PolicyAst) -> Vec<String> {
    let mut hits = Vec::new();
    let lower = src.to_ascii_lowercase();
    for p in PATTERNS {
        if pol.enables(p.name) {
            let maybe = match p.name {
                "SpectreV1" => {
                    lower.contains("load")
                        && !lower.contains("lfence")
                        && !lower.contains("sfence")
                }
                "SpectreV2" => lower.contains("indirect") && !lower.contains("retpoline"),
                "Meltdown" => {
                    lower.contains("store")
                        && lower.contains("load")
                        && !lower.contains("serialize")
                }
                _ => false,
            };
            if maybe {
                hits.push(p.name.to_string());
            }
        }
    }
    hits
}

/// Emit the full SMT-LIB2 query for a candidate pattern hit.
pub fn emit_pattern_query(name: &str) -> Option<String> {
    let p = PATTERNS.iter().find(|p| p.name == name)?;
    Some(format!(
        "; SemPattern candidate: {}\n(set-logic QF_ABV)\n(assert {})\n(check-sat)\n",
        p.name, p.query
    ))
}
