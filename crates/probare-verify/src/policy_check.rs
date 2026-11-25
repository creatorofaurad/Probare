//! Offline policy compliance checker: cryptographic policy hash equality + obligation accounting.

/// Result of checking bundle policy compliance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyCheck {
    /// Policy digest matches and every generated obligation was discharged.
    Valid,
    /// Compliance check failed with a diagnostic reason.
    Invalid {
        /// Human-readable reason for failure.
        why: String,
    },
}

/// Verify that `bundle_policy_hash` matches `probare_core::sha256(verification_policy)`
/// and that zero obligations were silently dropped (`generated == discharged`).
pub fn check_policy(
    bundle_policy_hash: &[u8; 32],
    verification_policy: &str,
    generated: usize,
    discharged: usize,
) -> PolicyCheck {
    let expected = probare_core::sha256(verification_policy.as_bytes());
    if &expected != bundle_policy_hash {
        return PolicyCheck::Invalid {
            why: "policy hash mismatch".into(),
        };
    }
    if generated != discharged {
        return PolicyCheck::Invalid {
            why: format!("{generated} generated vs {discharged} discharged — obligation dropped"),
        };
    }
    PolicyCheck::Valid
}
