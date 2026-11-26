//! Formal state-transition summaries `(Precondition P, PostconditionEffect E, Scope S)`
//! for refuted `SAT` obligations across memory-bounds, lifetime, and state-integrity classes.

use std::collections::{BTreeMap, BTreeSet};

use probare_ir::Formula;
use probare_smt::emit_formula;

/// High-level invariant violation class for compositional reachability modeling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DefectClass {
    /// Out-of-bounds access, allocation-size wrap/truncation, or modular cancellation.
    MemoryBounds,
    /// Use-after-free, double-free, or reference-count lifecycle error.
    Lifetime,
    /// Arithmetic overflow, missing precondition check, or corrupted shared state invariant.
    StateIntegrity,
}

impl DefectClass {
    /// Canonical lowercase label for serialization and audit reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MemoryBounds => "memory_bounds",
            Self::Lifetime => "lifetime",
            Self::StateIntegrity => "state_integrity",
        }
    }
}

/// Inter-procedural interaction scope `S` of a summarized defect.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    /// Confined to a single function's local state.
    Local(String),
    /// Acts on a named shared heap/buffer/struct object passed across functions.
    SharedObject(String),
    /// Reads or mutates a named module/kernel global state variable.
    GlobalState(String),
    /// Direct inter-procedural caller-to-callee flow edge.
    InterProcedural {
        /// Calling function name.
        caller: String,
        /// Invoked callee name.
        callee: String,
    },
}

impl Scope {
    /// Returns `true` when state effects in `self` can reach or influence preconditions in `other`.
    pub fn interacts_with(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::SharedObject(a), Self::SharedObject(b)) => a == b,
            (Self::GlobalState(a), Self::GlobalState(b)) => a == b,
            (Self::Local(a), Self::Local(b)) => a == b,
            (Self::InterProcedural { callee, .. }, Self::Local(b)) => callee == b,
            (Self::Local(a), Self::InterProcedural { caller, .. }) => a == caller,
            (
                Self::InterProcedural { callee: c1, .. },
                Self::InterProcedural { caller: c2, .. },
            ) => c1 == c2,
            (Self::InterProcedural { .. }, Self::SharedObject(_))
            | (Self::SharedObject(_), Self::InterProcedural { .. })
            | (Self::InterProcedural { .. }, Self::GlobalState(_))
            | (Self::GlobalState(_), Self::InterProcedural { .. }) => true,
            _ => false,
        }
    }

    /// Canonical human-readable scope descriptor.
    pub fn describe(&self) -> String {
        match self {
            Self::Local(f) => format!("local:{f}"),
            Self::SharedObject(o) => format!("shared_object:{o}"),
            Self::GlobalState(g) => format!("global_state:{g}"),
            Self::InterProcedural { caller, callee } => format!("interproc:{caller}->{callee}"),
        }
    }
}

/// Formal `(Precondition P, PostconditionEffect E, Scope S)` tuple summarizing a refuted `SAT`
/// obligation for compositional inter-procedural reachability analysis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefectSummary {
    /// Unique deterministic defect identifier.
    pub id: String,
    /// Enclosing function name.
    pub func_name: String,
    /// Source file path.
    pub source_file: String,
    /// Canonical obligation label from verifier.
    pub obligation_label: String,
    /// Violated obligation kind string (e.g. `"UnsignedOverflow"`, `"Oob"`, `"UseAfterFree"`).
    pub obligation_kind: String,
    /// Broad invariant class (`MemoryBounds`, `Lifetime`, `StateIntegrity`).
    pub class: DefectClass,
    /// Interaction scope `S`.
    pub scope: Scope,
    /// SMT-LIB2 variable declarations `(var_name -> smt_sort)` referenced by `P` and `E`.
    pub state_vars: BTreeMap<String, String>,
    /// Precondition `P` (SMT-LIB2 boolean expression required for this defect to trigger).
    pub precondition_smt: String,
    /// Postcondition effect `E` (SMT-LIB2 boolean expression holding after this defect triggers).
    pub postcondition_effect_smt: String,
    /// Whether this defect can serve as a trace entry point.
    pub is_entry_triggerable: bool,
    /// Whether triggering this defect constitutes a critical invariant violation sink.
    pub is_critical_sink: bool,
    /// Concrete variable assignments from the individual obligation's `SAT` witness.
    pub witness_values: BTreeMap<String, i128>,
}

impl DefectSummary {
    /// Returns the deterministic set of shared state variable names declared by this summary.
    pub fn var_names(&self) -> BTreeSet<String> {
        self.state_vars.keys().cloned().collect()
    }

    /// Returns `true` when `self` and `other` can interact either via [`Scope::interacts_with`]
    /// or via at least one shared SMT state variable.
    pub fn can_connect_to(&self, other: &Self) -> bool {
        if self.id == other.id {
            return false;
        }
        if self.scope.interacts_with(&other.scope) {
            return true;
        }
        self.state_vars
            .keys()
            .any(|k| other.state_vars.contains_key(k))
    }
}

/// Classifies an obligation kind string into `(DefectClass, is_critical_sink)`.
pub fn classify_obligation_kind(kind: &str) -> (DefectClass, bool) {
    let lower = kind.to_ascii_lowercase();
    if lower.contains("uaf")
        || lower.contains("useafterfree")
        || lower.contains("doublefree")
        || lower.contains("refcount")
    {
        (DefectClass::Lifetime, true)
    } else if lower.contains("oob")
        || lower.contains("heapcorruption")
        || lower.contains("null")
    {
        (DefectClass::MemoryBounds, true)
    } else if lower.contains("alloc") || lower.contains("trunc") || lower.contains("cancel") {
        (DefectClass::MemoryBounds, false)
    } else {
        (DefectClass::StateIntegrity, false)
    }
}

/// Constructs a [`DefectSummary`] directly from typed `probare-ir` [`Formula`] precondition `P`
/// and postcondition effect `E` plus scope `S`.
#[allow(clippy::too_many_arguments)]
pub fn summarize_refuted_obligation(
    id: impl Into<String>,
    func_name: impl Into<String>,
    source_file: impl Into<String>,
    obligation_label: impl Into<String>,
    obligation_kind: impl Into<String>,
    scope: Scope,
    state_vars: BTreeMap<String, String>,
    precondition: &Formula,
    effect: &Formula,
    is_entry_triggerable: bool,
    critical_override: Option<bool>,
    witness_values: BTreeMap<String, i128>,
) -> DefectSummary {
    let kind_s = obligation_kind.into();
    let (class, default_critical) = classify_obligation_kind(&kind_s);
    DefectSummary {
        id: id.into(),
        func_name: func_name.into(),
        source_file: source_file.into(),
        obligation_label: obligation_label.into(),
        obligation_kind: kind_s,
        class,
        scope,
        state_vars,
        precondition_smt: emit_formula(precondition),
        postcondition_effect_smt: emit_formula(effect),
        is_entry_triggerable,
        is_critical_sink: critical_override.unwrap_or(default_critical),
        witness_values,
    }
}
