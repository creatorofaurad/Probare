//! Automated Counterexample-Guided Loop Unwinding (CEGAR).

use crate::verify::{verify_module_with_bound, LlvmVerificationReport};

/// Automatically infers the loop unwind bound using iterative refinement.
pub fn verify_with_cegar(source: &str, max_k: u64) -> LlvmVerificationReport {
    let mut k = 1;
    let mut last_report = None;

    while k <= max_k {
        let report = verify_module_with_bound(source, k);
        last_report = Some(report.clone());

        // If we reach a decisive verdict, we return early
        let code = report.outcome.code();
        if code == "refuted" || code == "proved" || code == "unsat" {
            return report;
        }

        k += 1;
    }

    last_report.unwrap_or_else(|| verify_module_with_bound(source, 1))
}
