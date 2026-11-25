//! Independent refinement-chain checker (air-gapped, `<2MB` standalone verifier).

/// Result of checking a refinement chain or proof certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckResult {
    /// All queries, hashes, logics, and chain commitments verified cleanly.
    Valid,
    /// Verification failed with an explicit diagnostic reason.
    Invalid {
        /// Human-readable description of the validation failure.
        why: String,
    },
}

/// Verify a hash-chained sequence of `(smt_query, expected_step_sha256)` refinement proofs:
/// 1. Every query contains `(check-sat)` and the `expected_logic`.
/// 2. Every query's `probare_core::sha256` equals its committed step hash.
/// 3. The chained fold `sha256(acc || step_hash)` equals `chain_hash`.
pub fn check_chain(
    steps: &[(String, [u8; 32])],
    expected_logic: &str,
    chain_hash: &[u8; 32],
) -> CheckResult {
    let mut acc = [0u8; 32];
    for (query, step_hash) in steps {
        if !query.contains("(check-sat)") {
            return CheckResult::Invalid {
                why: "missing check-sat".into(),
            };
        }
        if !query.contains(expected_logic) {
            return CheckResult::Invalid {
                why: format!("expected logic {expected_logic}"),
            };
        }
        let h = probare_core::sha256(query.as_bytes());
        if &h != step_hash {
            return CheckResult::Invalid {
                why: "step hash mismatch".into(),
            };
        }
        let mut input = Vec::with_capacity(64);
        input.extend_from_slice(&acc);
        input.extend_from_slice(&h);
        acc = probare_core::sha256(&input);
    }
    if &acc != chain_hash {
        return CheckResult::Invalid {
            why: "chain hash mismatch".into(),
        };
    }
    CheckResult::Valid
}

/// Independently validates structural integrity of a DRAT, Alethe, or LSP certificate.
pub fn check_certificate(format: &str, cert: &str) -> CheckResult {
    match format {
        "DRAT" | "drat" => {
            let mut clauses = 0usize;
            for line in cert.lines() {
                let l = line.trim();
                if l.is_empty() || l.starts_with('c') {
                    continue;
                }
                if l == "0" || l.ends_with(" 0") {
                    clauses += 1;
                } else {
                    return CheckResult::Invalid {
                        why: format!("malformed DRAT clause: {l}"),
                    };
                }
            }
            if clauses == 0 {
                CheckResult::Invalid {
                    why: "empty DRAT certificate".into(),
                }
            } else {
                CheckResult::Valid
            }
        }
        "Alethe" | "alethe" => {
            let mut depth = 0i32;
            for b in cert.bytes() {
                match b {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth < 0 {
                            return CheckResult::Invalid {
                                why: "unbalanced Alethe closing parenthesis".into(),
                            };
                        }
                    }
                    _ => {}
                }
            }
            if depth != 0 || !cert.contains("(step") {
                CheckResult::Invalid {
                    why: "invalid Alethe certificate structure".into(),
                }
            } else {
                CheckResult::Valid
            }
        }
        "LSP" | "lsp" => {
            if cert.contains("\"protocol\":\"LSP\"") && cert.contains("\"steps\"") {
                CheckResult::Valid
            } else {
                CheckResult::Invalid {
                    why: "invalid LSP certificate structure".into(),
                }
            }
        }
        other => CheckResult::Invalid {
            why: format!("unsupported certificate format: {other}"),
        },
    }
}
