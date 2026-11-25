//! Interpolation-based CEGAR refinement loop replacing simple `k`-increment;
//! automatically falls back to `k`-increment when interpolation returns `None`.

/// Interpolation CEGAR outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CegarOutcome {
    /// Property proved under the refined abstraction.
    Proved,
    /// Genuine counterexample found (not spurious).
    Refuted {
        /// Concrete counterexample trace steps.
        cex: Vec<String>,
    },
    /// Iteration budget exhausted without a conclusive proof or real counterexample.
    Unknown,
}

/// Interpolation-based CEGAR refinement loop.
///
/// On each spurious counterexample, invokes `interpolant(path_cond, suffix)` (wired to
/// `probare_smt::interpolation` / MathSAT5 / OpenSMT at the boundary) to strengthen
/// the abstraction. If interpolation fails, falls back monotonically to `k`-increment.
pub fn cegar_interp(
    verify: &dyn Fn(&[String]) -> CegarOutcome,
    interpolant: &dyn Fn(&str, &str) -> Option<String>,
    path_cond: &str,
    max_iter: usize,
) -> CegarOutcome {
    let mut constraints: Vec<String> = Vec::new();
    let mut k = 1usize;
    for _ in 0..max_iter {
        match verify(&constraints) {
            CegarOutcome::Proved => return CegarOutcome::Proved,
            CegarOutcome::Refuted { cex } => {
                let path = cex.join(" ");
                match interpolant(path_cond, &path) {
                    Some(itp) => {
                        if !constraints.contains(&itp) {
                            constraints.push(itp);
                        } else {
                            // Interpolant already present => real counterexample.
                            return CegarOutcome::Refuted { cex };
                        }
                    }
                    None => {
                        k += 1;
                        constraints.push(format!("(k_unroll {k})"));
                    }
                }
            }
            CegarOutcome::Unknown => {
                k += 1;
                constraints.push(format!("(k_unroll {k})"));
            }
        }
    }
    CegarOutcome::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn cegar_refines_with_interpolant_then_proves() {
        let calls = Cell::new(0usize);
        let outcome = cegar_interp(
            &|constraints| {
                let n = calls.get();
                calls.set(n + 1);
                if constraints.iter().any(|c| c == "(<= x 10)") {
                    CegarOutcome::Proved
                } else {
                    CegarOutcome::Refuted {
                        cex: vec!["x=11".into()],
                    }
                }
            },
            &|_prefix, _suffix| Some("(<= x 10)".into()),
            "(= x 0)",
            8,
        );
        assert_eq!(outcome, CegarOutcome::Proved);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn cegar_falls_back_to_k_increment_when_no_interpolant() {
        let outcome = cegar_interp(
            &|constraints| {
                if constraints.iter().any(|c| c == "(k_unroll 3)") {
                    CegarOutcome::Proved
                } else {
                    CegarOutcome::Unknown
                }
            },
            &|_, _| None,
            "true",
            8,
        );
        assert_eq!(outcome, CegarOutcome::Proved);
    }
}
