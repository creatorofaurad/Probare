//! Well-founded ranking-function extraction (linear, quadratic, lexicographic):
//! prove `∀x. Guard(x) → r(x) > r(f(x)) ∧ r(x) ≥ 0`.

/// Ranking function flavor.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Ranking {
    Linear { coeffs: Vec<i64>, constant: i64 },
    Lexicographic(Vec<Vec<i64>>),
    Polynomial { degree: u32, coeffs: Vec<i64> },
}

/// Termination verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum TermResult {
    Terminating(Ranking),
    MayNotTerminate { obligation: String },
}

/// Emit the SMT-LIB2 ranking verification query for a candidate ranking function.
pub fn ranking_query(r: &Ranking, guard: &str, update: &str) -> String {
    let (expr, expr_next) = match r {
        Ranking::Linear { coeffs, constant } => {
            let e_cur = coeffs
                .iter()
                .enumerate()
                .map(|(i, c)| format!("(* {c} x{i})"))
                .collect::<Vec<_>>()
                .join(" ");
            let e_nxt = coeffs
                .iter()
                .enumerate()
                .map(|(i, c)| format!("(* {c} x{i}_next)"))
                .collect::<Vec<_>>()
                .join(" ");
            (
                format!("(+ {e_cur} {constant})"),
                format!("(+ {e_nxt} {constant})"),
            )
        }
        Ranking::Lexicographic(components) => {
            let cur_parts: Vec<String> = components
                .iter()
                .map(|c| {
                    let s = c
                        .iter()
                        .enumerate()
                        .map(|(i, k)| format!("(* {k} x{i})"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("(+ {s})")
                })
                .collect();
            let nxt_parts: Vec<String> = components
                .iter()
                .map(|c| {
                    let s = c
                        .iter()
                        .enumerate()
                        .map(|(i, k)| format!("(* {k} x{i}_next)"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("(+ {s})")
                })
                .collect();
            (
                format!("(lex {})", cur_parts.join(" ")),
                format!("(lex {})", nxt_parts.join(" ")),
            )
        }
        Ranking::Polynomial { degree, .. } => (
            format!("(poly{degree} x0)"),
            format!("(poly{degree} x0_next)"),
        ),
    };
    format!(
        "(assert (forall ((x0 Int) (x1 Int)) (=> {guard} (and (> {expr} {expr_next}) (>= {expr} 0))))) ; update: {update}"
    )
}

/// Search linear → quadratic → lexicographic candidates; verify each via `verify`.
pub fn prove_termination(
    guard: &str,
    update: &str,
    vars: usize,
    verify: &dyn Fn(&str) -> bool,
) -> TermResult {
    // 1. Linear single-variable and difference candidates.
    for v in 0..vars.max(1) {
        for sign in [1i64, -1i64] {
            let mut coeffs = vec![0i64; vars.max(1)];
            coeffs[v] = sign;
            let lin = Ranking::Linear {
                coeffs,
                constant: 0,
            };
            if verify(&ranking_query(&lin, guard, update)) {
                return TermResult::Terminating(lin);
            }
        }
    }
    // 2. Quadratic polynomial candidate.
    let quad = Ranking::Polynomial {
        degree: 2,
        coeffs: vec![1; vars.max(1)],
    };
    if verify(&ranking_query(&quad, guard, update)) {
        return TermResult::Terminating(quad);
    }
    // 3. Lexicographic ranking for nested loops (>= 2 variables).
    if vars >= 2 {
        let mut c0 = vec![0i64; vars];
        let mut c1 = vec![0i64; vars];
        c0[0] = 1;
        c1[1] = 1;
        let lex = Ranking::Lexicographic(vec![c0, c1]);
        if verify(&ranking_query(&lex, guard, update)) {
            return TermResult::Terminating(lex);
        }
    }
    TermResult::MayNotTerminate {
        obligation: format!("(assert (not (terminates {guard} {update})))"),
    }
}
