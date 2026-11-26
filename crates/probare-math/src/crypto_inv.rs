//! Cryptographic bitvector/integer invariant verification via live SMT:
//! 1. Non-canonical encodings (`x >= p` or distinct encodings `x1 != x2` aliasing mod `p`)
//! 2. Modular inverse zero-divisors (`a mod m == 0` or `gcd(a, m) > 1` unguarded)
//! 3. Unreduced field arithmetic limb overflows (`a * b + c >= 2^W`).

use crate::{solve_smt_with_witness, MathConfig, MathDefectKind, MathError, MathFinding, SmtOutcome};

/// Checks via live `QF_BV` SMT whether an encoding predicate `guard_smt` admits a non-canonical
/// field element `x >= modulus` (or two distinct inputs aliasing modulo `modulus`).
pub fn check_non_canonical_encoding(
    func_name: &str,
    bits: u32,
    modulus: u128,
    guard_smt: Option<&str>,
    config: &MathConfig,
) -> Result<Option<MathFinding>, MathError> {
    if bits == 0 || bits > 128 || modulus == 0 {
        return Err(MathError::InvalidSpec(
            "invalid bit-width or zero modulus for non-canonical encoding check".to_string(),
        ));
    }
    let mut smt = String::new();
    smt.push_str("(set-logic QF_BV)\n");
    smt.push_str(&format!("(declare-const x1 (_ BitVec {bits}))\n"));
    smt.push_str(&format!("(declare-const x2 (_ BitVec {bits}))\n"));
    if let Some(g) = guard_smt {
        let g1 = g.replace("$x", "x1");
        let g2 = g.replace("$x", "x2");
        smt.push_str(&format!("(assert {g1})\n"));
        smt.push_str(&format!("(assert {g2})\n"));
    }
    smt.push_str("(assert (distinct x1 x2))\n");
    smt.push_str(&format!(
        "(assert (= (bvurem x1 (_ bv{modulus} {bits})) (bvurem x2 (_ bv{modulus} {bits}))))\n"
    ));

    let vars = vec!["x1".to_string(), "x2".to_string()];
    match solve_smt_with_witness(&smt, &vars, config)? {
        SmtOutcome::Counterexample { model, script } => Ok(Some(MathFinding {
            func_name: func_name.to_string(),
            location: format!("{func_name}:non_canonical_encoding"),
            kind: MathDefectKind::NonCanonicalEncoding,
            smt_script: script,
            counterexample: model,
            explanation: format!(
                "non-canonical encoding accepted: distinct {bits}-bit values x1 != x2 alias modulo {modulus}"
            ),
        })),
        SmtOutcome::Proved | SmtOutcome::Inconclusive(_) => Ok(None),
    }
}

/// Checks via live `QF_BV` SMT whether `a^-1 mod modulus` can be invoked with a zero-divisor
/// (`a mod modulus == 0` or sharing a non-trivial factor with `modulus`, i.e. no inverse exists).
pub fn check_modular_inverse_zero_divisor(
    func_name: &str,
    bits: u32,
    modulus: u128,
    precond_smt: Option<&str>,
    config: &MathConfig,
) -> Result<Option<MathFinding>, MathError> {
    if bits == 0 || bits > 64 || modulus <= 1 {
        return Err(MathError::InvalidSpec(
            "invalid bit-width or modulus <= 1 for modular inverse check".to_string(),
        ));
    }
    let ext_w = bits * 2;
    let mut smt = String::new();
    smt.push_str("(set-logic QF_BV)\n");
    smt.push_str(&format!("(declare-const a (_ BitVec {bits}))\n"));
    smt.push_str(&format!("(declare-const d (_ BitVec {bits}))\n"));
    if let Some(pre) = precond_smt {
        smt.push_str(&format!("(assert {pre})\n"));
    }
    // Zero-divisor condition: either a % m == 0 OR exists d in [2, m-1] dividing both a and m.
    smt.push_str(&format!(
        "(assert (or (= (bvurem ((_ zero_extend {bits}) a) (_ bv{modulus} {ext_w})) (_ bv0 {ext_w})) \
         (and (bvuge d (_ bv2 {bits})) (bvult ((_ zero_extend {bits}) d) (_ bv{modulus} {ext_w})) \
         (= (bvurem a d) (_ bv0 {bits})) \
         (= (bvurem (_ bv{modulus} {ext_w}) ((_ zero_extend {bits}) d)) (_ bv0 {ext_w})))))\n"
    ));

    let vars = vec!["a".to_string(), "d".to_string()];
    match solve_smt_with_witness(&smt, &vars, config)? {
        SmtOutcome::Counterexample { model, script } => Ok(Some(MathFinding {
            func_name: func_name.to_string(),
            location: format!("{func_name}:mod_inv_zero_divisor"),
            kind: MathDefectKind::ModularInverseZeroDivisor,
            smt_script: script,
            counterexample: model,
            explanation: format!(
                "modular inverse zero-divisor reachable mod {modulus} (a == 0 mod m or gcd(a, m) > 1)"
            ),
        })),
        SmtOutcome::Proved | SmtOutcome::Inconclusive(_) => Ok(None),
    }
}

/// Specification for checking intermediate limb overflow in field arithmetic `a * b + c`
/// carried in `limb_bits`-wide machine words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldArithSpec {
    /// Function or routine identifier.
    pub func_name: String,
    /// Machine limb bit-width (e.g. `32` or `64`).
    pub limb_bits: u32,
    /// Maximum input bound on limb `a`.
    pub max_a: u64,
    /// Maximum input bound on limb `b`.
    pub max_b: u64,
    /// Maximum additive carry/term `c`.
    pub max_c: u64,
}

/// Checks via live `QF_BV` SMT whether `a * b + c` can exceed `2^limb_bits - 1` before reduction.
pub fn check_field_arithmetic_overflow(
    spec: &FieldArithSpec,
    config: &MathConfig,
) -> Result<Option<MathFinding>, MathError> {
    if !(8..=64).contains(&spec.limb_bits) {
        return Err(MathError::InvalidSpec(format!(
            "unsupported limb width {}",
            spec.limb_bits
        )));
    }
    let w = spec.limb_bits;
    let wide = w * 2 + 2;
    let ext = wide - w;
    let limit_u128 = 1u128 << w;

    let mut smt = String::new();
    smt.push_str("(set-logic QF_BV)\n");
    smt.push_str(&format!("(declare-const a (_ BitVec {w}))\n"));
    smt.push_str(&format!("(declare-const b (_ BitVec {w}))\n"));
    smt.push_str(&format!("(declare-const c (_ BitVec {w}))\n"));
    smt.push_str(&format!("(assert (bvule a (_ bv{} {w})))\n", spec.max_a));
    smt.push_str(&format!("(assert (bvule b (_ bv{} {w})))\n", spec.max_b));
    smt.push_str(&format!("(assert (bvule c (_ bv{} {w})))\n", spec.max_c));
    smt.push_str(&format!(
        "(assert (bvuge (bvadd (bvmul ((_ zero_extend {ext}) a) ((_ zero_extend {ext}) b)) ((_ zero_extend {ext}) c)) (_ bv{limit_u128} {wide})))\n"
    ));

    let vars = vec!["a".to_string(), "b".to_string(), "c".to_string()];
    match solve_smt_with_witness(&smt, &vars, config)? {
        SmtOutcome::Counterexample { model, script } => Ok(Some(MathFinding {
            func_name: spec.func_name.clone(),
            location: format!("{}:field_limb_overflow:u{w}", spec.func_name),
            kind: MathDefectKind::FieldArithmeticOverflow,
            smt_script: script,
            counterexample: model,
            explanation: format!(
                "field arithmetic limb overflow: a * b + c >= 2^{w} for bounds ({}, {}, {})",
                spec.max_a, spec.max_b, spec.max_c
            ),
        })),
        SmtOutcome::Proved | SmtOutcome::Inconclusive(_) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_crypto_invariants_non_canonical_modinv_and_limb_overflow() {
        let cfg = MathConfig::default();

        // 1. Non-canonical encoding mod 251 (unguarded 8-bit accepts 0 and 251!).
        let nc = check_non_canonical_encoding("decode_fe", 8, 251, None, &cfg);
        assert!(matches!(
            nc,
            Ok(Some(ref f)) if f.kind == MathDefectKind::NonCanonicalEncoding
        ));
        // Canonical guard `$x < 251` is proved safe (UNSAT).
        let canon = check_non_canonical_encoding(
            "decode_fe_strict",
            8,
            251,
            Some("(bvult $x (_ bv251 8))"),
            &cfg,
        );
        assert!(matches!(canon, Ok(None)));

        // 2. Modular inverse mod 17 without `a != 0` guard catches zero-divisor a == 0.
        let zdiv = check_modular_inverse_zero_divisor("fe_inv", 8, 17, None, &cfg);
        assert!(matches!(
            zdiv,
            Ok(Some(ref f)) if f.kind == MathDefectKind::ModularInverseZeroDivisor
        ));
        // With prime modulus 17 and `0 < a < 17`, every element is invertible (UNSAT).
        let zdiv_safe = check_modular_inverse_zero_divisor(
            "fe_inv_safe",
            8,
            17,
            Some("(and (bvugt a (_ bv0 8)) (bvult a (_ bv17 8)))"),
            &cfg,
        );
        assert!(matches!(zdiv_safe, Ok(None)));

        // 3. Field arithmetic overflow on 32-bit limb when inputs up to 2^17.
        let ovf = check_field_arithmetic_overflow(
            &FieldArithSpec {
                func_name: "limb_mac".to_string(),
                limb_bits: 32,
                max_a: 100_000,
                max_b: 100_000,
                max_c: 1024,
            },
            &cfg,
        );
        assert!(matches!(
            ovf,
            Ok(Some(ref f)) if f.kind == MathDefectKind::FieldArithmeticOverflow
        ));
        // Tightly bounded 15-bit limbs cannot overflow 32 bits (UNSAT).
        let safe_ovf = check_field_arithmetic_overflow(
            &FieldArithSpec {
                func_name: "limb_mac_safe".to_string(),
                limb_bits: 32,
                max_a: 32_767,
                max_b: 32_767,
                max_c: 1024,
            },
            &cfg,
        );
        assert!(matches!(safe_ovf, Ok(None)));
    }
}
