//! Whole-kernel invariant composition from per-module interface contracts and global invariants.

use crate::interface::{check_composition, InterfaceContract};

/// Whole-kernel composed verification result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelVerdict {
    pub modules_proved: usize,
    pub composition_queries: Vec<String>,
    pub global_invariants: Vec<String>,
    pub pch_path: String,
}

/// Compose all module assume/guarantee contracts together with the three normative
/// whole-kernel global invariants (page tables, slab allocator, RCU progress).
pub fn compose(contracts: &[InterfaceContract]) -> KernelVerdict {
    let mut queries = Vec::new();
    for a in contracts {
        for b in contracts {
            if a.module != b.module {
                queries.push(check_composition(a, b));
            }
        }
    }
    let global = vec![
        String::from("(assert page_tables_consistent)"),
        String::from("(assert slab_intact)"),
        String::from("(assert rcu_progressing)"),
    ];
    KernelVerdict {
        modules_proved: contracts.len(),
        composition_queries: queries,
        global_invariants: global,
        pch_path: "kernel.pch".into(),
    }
}
