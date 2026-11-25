//! Autoformalization: declarative policy → verification conditions, with SER
//! memory-subset reduction, side-channel semantic patterns, and iterative Tarjan call graphs.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod callgraph;
pub mod micro_update;
pub mod policy;
pub mod sempat;
pub mod vc_template;

#[cfg(test)]
mod tests;

pub use callgraph::{infer_contract, scc_tarjan, CallGraph};
pub use micro_update::{compute_ser, compute_ser_from_memory, SerAbstraction};
pub use policy::{glob_match, parse_policy, Assumption, PolicyAst, PolicyError, Section, Target};
pub use sempat::{emit_pattern_query, scan, SemPattern, PATTERNS};
pub use vc_template::{VcTemplate, VC_TEMPLATES};

/// Full autoformalization pass for one function/IR unit under a TOML verification policy.
pub fn autoform(src: &str, policy_toml: &str) -> Result<Vec<String>, PolicyError> {
    let pol = policy::parse_policy(policy_toml)?;
    let mut vcs = Vec::new();
    for t in VC_TEMPLATES {
        if pol.enables(t.name) {
            vcs.push(t.instantiate(src));
        }
    }
    let ser = micro_update::compute_ser(src);
    if !ser.relevant.is_empty() {
        vcs.push(ser.smt);
    }
    for hit in sempat::scan(src, &pol) {
        if let Some(q) = sempat::emit_pattern_query(&hit) {
            vcs.push(q);
        }
    }
    Ok(vcs)
}
