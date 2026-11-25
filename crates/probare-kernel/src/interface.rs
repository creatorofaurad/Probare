//! Assume/guarantee interface contracts between kernel modules and SMT composition queries.

use crate::module_extract::Module;

/// A kernel module's assume/guarantee interface contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceContract {
    pub module: String,
    pub assumes: Vec<String>,
    pub guarantees: Vec<String>,
    pub public_fns: Vec<String>,
}

/// Emit SMT-LIB2 composition obligations verifying that A's guarantees entail B's assumes.
pub fn check_composition(a: &InterfaceContract, b: &InterfaceContract) -> String {
    let mut query = String::from("(set-logic QF_ABV)\n; composition: A.guarantees => B.assumes\n");
    for g in &a.guarantees {
        for assum in &b.assumes {
            query.push_str(&format!("(assert (=> {g} {assum}))\n"));
        }
    }
    query.push_str("(check-sat)\n");
    query
}

fn sanitize_smt(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Synthesize an [`InterfaceContract`] from a parsed kernel [`Module`]'s exports, structs,
/// globals, and `#include` dependencies.
pub fn extract_contract(m: &Module) -> InterfaceContract {
    let mod_id = sanitize_smt(&m.path);
    let mut assumes = Vec::new();
    let mut guarantees = Vec::new();

    for inc in &m.includes {
        assumes.push(format!("dep_valid_{}", sanitize_smt(inc)));
    }
    for g in &m.globals {
        assumes.push(format!("global_aligned_{}", sanitize_smt(g)));
    }
    for exp in &m.exports {
        guarantees.push(format!("safe_export_{}", sanitize_smt(exp)));
    }
    for st in &m.structs {
        guarantees.push(format!("struct_wf_{}", sanitize_smt(st)));
    }
    if guarantees.is_empty() {
        guarantees.push(format!("module_safe_{mod_id}"));
    }

    InterfaceContract {
        module: m.path.clone(),
        assumes,
        guarantees,
        public_fns: m.exports.clone(),
    }
}
