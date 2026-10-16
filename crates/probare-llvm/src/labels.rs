//! Obligation label construction and validation (playbook T5/T6 format).
//!
//! Lane G (Gemini) extends this file for T6 (deduplication, ordering,
//! validation). The core format is fixed:
//!
//! ```text
//! <function>:<block>:<instr>:<kind>
//! ```

/// Builds the canonical obligation label from its four components.
///
/// SPEC: T6.R001
pub fn obligation_label(function: &str, block: &str, instr: &str, kind: &str) -> String {
    format!("{function}:{block}:{instr}:{kind}")
}

/// Errors that can occur during label ordering and uniqueness checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabelError {
    /// Two obligations have identical labels.
    /// SPEC: T6.R002
    DuplicateLabel(String),
    /// An obligation has an empty label.
    /// SPEC: T6.R008
    EmptyLabel,
}

impl std::fmt::Display for LabelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LabelError::DuplicateLabel(l) => write!(f, "duplicate obligation label: {l}"),
            LabelError::EmptyLabel => write!(f, "empty obligation label"),
        }
    }
}

impl std::error::Error for LabelError {}

/// Verifies and sorts a slice of obligations or items with labels lexicographically,
/// ensuring uniqueness.
///
/// SPEC: T6.R002, T6.R003, T6.R006, T6.R007, T6.R008
pub fn sort_and_verify_unique_labels<T, F>(
    items: &mut [T],
    mut get_label: F,
) -> Result<(), LabelError>
where
    F: FnMut(&T) -> &str,
{
    // Check no empty labels
    for item in items.iter() {
        let label = get_label(item);
        if label.is_empty() {
            return Err(LabelError::EmptyLabel);
        }
    }

    // Sort lexicographically by label
    items.sort_by(|a, b| {
        if probare_core::mutant!("M302", true, false) {
            get_label(b).cmp(get_label(a))
        } else {
            get_label(a).cmp(get_label(b))
        }
    });

    // Check uniqueness (adjacent check after sort)
    for i in 1..items.len() {
        let prev = get_label(&items[i - 1]);
        let curr = get_label(&items[i]);
        if prev == curr {
            return Err(LabelError::DuplicateLabel(curr.to_string()));
        }
    }

    Ok(())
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

    #[test]
    fn test_t6_sort_and_uniqueness() {
        let mut labels = vec![
            "foo:b:2:DivZero".to_string(),
            "bar:a:1:AddNsw".to_string(),
            "foo:a:1:AddNsw".to_string(),
        ];
        let res = sort_and_verify_unique_labels(&mut labels, |s| s.as_str());
        assert!(res.is_ok());
        assert_eq!(
            labels,
            vec!["bar:a:1:AddNsw", "foo:a:1:AddNsw", "foo:b:2:DivZero",]
        );
    }

    #[test]
    fn test_t6_collision_returns_error() {
        let mut labels = vec![
            "foo:a:1:AddNsw".to_string(),
            "bar:a:1:AddNsw".to_string(),
            "foo:a:1:AddNsw".to_string(),
        ];
        let res = sort_and_verify_unique_labels(&mut labels, |s| s.as_str());
        assert_eq!(
            res,
            Err(LabelError::DuplicateLabel("foo:a:1:AddNsw".to_string()))
        );
    }

    #[test]
    fn test_t6_empty_label_returns_error() {
        let mut labels = vec!["".to_string()];
        let res = sort_and_verify_unique_labels(&mut labels, |s| s.as_str());
        assert_eq!(res, Err(LabelError::EmptyLabel));
    }
}
