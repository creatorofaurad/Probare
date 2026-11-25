//! Offline ISA semantics checker: validates mnemonics against semantics tables,
//! checks memory accesses stay inside the address space, and verifies CFG targets.

/// Result of an ISA or CFG structural validation check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IsaCheck {
    /// Every decoded instruction, memory access, and CFG target is valid.
    Valid,
    /// Validation failed with a diagnostic explanation.
    Invalid {
        /// Human-readable reason for failure.
        why: String,
    },
}

/// Check a machine-code instruction sequence against an ISA row predicate and address-space bounds.
pub fn check_isa(
    mnemonics: &[String],
    rows_present: &dyn Fn(&str) -> bool,
    addr_space: (u64, u64),
    accesses: &[u64],
) -> IsaCheck {
    for m in mnemonics {
        if !rows_present(m) {
            return IsaCheck::Invalid {
                why: format!("unknown instruction {m}"),
            };
        }
    }
    for &a in accesses {
        if a < addr_space.0 || a >= addr_space.1 {
            return IsaCheck::Invalid {
                why: format!("access {a} out of address space"),
            };
        }
    }
    IsaCheck::Valid
}

/// Check CFG structure: every branch target must land on a valid basic-block start address.
pub fn check_cfg(block_starts: &[u64], branch_targets: &[u64]) -> IsaCheck {
    for t in branch_targets {
        if !block_starts.contains(t) {
            return IsaCheck::Invalid {
                why: format!("branch to {t} not a block start"),
            };
        }
    }
    IsaCheck::Valid
}
