//! Polynomial invariant synthesis (degree <= 3) via SMT constraint solving.

/// A polynomial template over `vars` with unknown integer coefficients.
#[derive(Debug, Clone)]
pub struct PolyTemplate {
    /// Maximum total degree (1..=3).
    pub degree: u32,
    /// Program variable names.
    pub vars: Vec<String>,
    /// Exponent vectors of all monomials of total degree `<= degree`.
    pub monomials: Vec<Vec<u32>>,
}

/// Synthesis result.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum PolyResult {
    Found { coeffs: Vec<i64>, degree: u32 },
    NotFound,
}

/// Enumerate all monomial exponent vectors of total degree `<= d` over `n` variables.
pub fn monomials(n: usize, d: u32) -> Vec<Vec<u32>> {
    fn rec(n: usize, rem: u32, cur: &mut Vec<u32>, out: &mut Vec<Vec<u32>>) {
        if n == 0 {
            out.push(cur.clone());
            return;
        }
        for e in 0..=rem {
            cur[n - 1] = e;
            rec(n - 1, rem - e, cur, out);
        }
    }
    let mut out = Vec::new();
    let mut cur = vec![0; n];
    rec(n, d, &mut cur, &mut out);
    out.sort();
    out.dedup();
    out
}

/// Render the symbolic polynomial `∑ c_i * ∏ x_j^{e_{ij}}` in SMT-LIB2.
fn render_poly(t: &PolyTemplate, suffix: &str) -> String {
    let mut terms = Vec::with_capacity(t.monomials.len());
    for (i, exps) in t.monomials.iter().enumerate() {
        let mut factors = vec![format!("c{i}")];
        for (v_idx, &exp) in exps.iter().enumerate() {
            if let Some(vname) = t.vars.get(v_idx) {
                for _ in 0..exp {
                    factors.push(format!("{vname}{suffix}"));
                }
            }
        }
        if factors.len() == 1 {
            terms.push(factors[0].clone());
        } else {
            terms.push(format!("(* {})", factors.join(" ")));
        }
    }
    if terms.is_empty() {
        String::from("0")
    } else if terms.len() == 1 {
        terms[0].clone()
    } else {
        format!("(+ {})", terms.join(" "))
    }
}

/// Generate initiation + consecution SMT constraints for a polynomial template.
pub fn gen_constraints(t: &PolyTemplate, init: &str, body: &str) -> String {
    let mut smt = String::from("(set-logic QF_NIA)\n");
    for i in 0..t.monomials.len() {
        smt.push_str(&format!("(declare-const c{i} Int)\n"));
    }
    let p_cur = render_poly(t, "");
    let p_nxt = render_poly(t, "_next");
    smt.push_str(&format!("; init: {init}\n(assert (=> {init} (>= {p_cur} 0)))\n"));
    smt.push_str(&format!(
        "; body: {body}\n(assert (=> (and (>= {p_cur} 0) {body}) (>= {p_nxt} 0)))\n(check-sat)\n"
    ));
    smt
}

/// Synthesize a polynomial invariant escalating degree `1 -> 2 -> 3`.
pub fn synthesize(
    vars: &[String],
    init: &str,
    body: &str,
    solve: &dyn Fn(&str) -> Option<Vec<i64>>,
) -> PolyResult {
    for d in 1..=3 {
        let t = PolyTemplate {
            degree: d,
            vars: vars.to_vec(),
            monomials: monomials(vars.len(), d),
        };
        let q = gen_constraints(&t, init, body);
        if let Some(coeffs) = solve(&q) {
            return PolyResult::Found { coeffs, degree: d };
        }
    }
    PolyResult::NotFound
}
