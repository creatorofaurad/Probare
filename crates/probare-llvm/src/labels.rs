//! Obligation label construction (playbook T5/T6 format).
//!
//! Lane G (Gemini) extends this file for T6 (deduplication, ordering,
//! source-mapping). The core format is fixed:
//!
//! ```text
//! <function>:<block>:<instr>:<kind>
//! ```

/// Builds the canonical obligation label from its four components.
///
/// `function` is the function name without the leading `@`, `block` the basic
/// block name (`entry` or a numeric/named label), `instr` the SSA result name
/// or a positional marker for result-less instructions, and `kind` the
/// obligation kind (e.g. `AddNsw`, `DivZero`, `ShiftRange`, `NegMin`,
/// `Unreachable`).
pub fn obligation_label(function: &str, block: &str, instr: &str, kind: &str) -> String {
    format!("{function}:{block}:{instr}:{kind}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_has_four_components() {
        let l = obligation_label("f3", "10", "%11", "AddNsw");
        assert_eq!(l, "f3:10:%11:AddNsw");
    }

    #[test]
    fn label_handles_entry_block() {
        let l = obligation_label("f2", "entry", "%3", "AddNsw");
        assert_eq!(l, "f2:entry:%3:AddNsw");
    }

    #[test]
    fn unreachable_kind() {
        let l = obligation_label("f", "4", "unreachable", "Unreachable");
        assert_eq!(l, "f:4:unreachable:Unreachable");
    }
}
