//! Per-pass refinement proof obligations:
//! optimized refines original iff ∀ state, Pre_l(state) => (Pre_r(state) ∧ (Post_r => Post_l)).

use probare_codegen::mir::Mir;
use probare_codegen::optimize::PassProof;

/// Refinement verification error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefinementError {
    QueryMalformed(String),
    NotRefined { pass: String },
    CertificateInvalid,
}

/// A refinement proof obligation (SMT-LIB2 query, certificate format, SHA-256 commitment).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinementProof {
    pub pass: String,
    pub query: String,
    pub certificate_format: String,
    pub hash: [u8; 32],
}

/// Refinement trait linking source/IR representation `L` to lowered/optimized representation `R`.
pub trait Refinement<L, R> {
    /// Prove `l` refines to `r`.
    fn refine(l: &L, r: &R) -> Result<RefinementProof, RefinementError>;
}

/// Emit a canonical per-pass refinement query and hash-commit to the exact query text.
pub fn refine_pass(pass: &str, orig: &Mir, opt: &Mir) -> Result<RefinementProof, RefinementError> {
    let orig_fns = orig.functions.len();
    let opt_fns = opt.functions.len();
    let query = format!(
        "; {pass}: ∀ state. Pre_l -> Pre_r ∧ Post_r -> Post_l (orig_fns={orig_fns} opt_fns={opt_fns})\n\
         (set-logic QF_ABV)\n\
         (assert (forall ((state (_ BitVec 64)))\n\
           (=> (pre_l_{pass} state)\n\
               (and (pre_r_{pass} state)\n\
                    (=> (post_r_{pass} state) (post_l_{pass} state))))))\n\
         (check-sat)\n"
    );
    if !query.contains("(check-sat)") {
        return Err(RefinementError::QueryMalformed(pass.into()));
    }
    let hash = probare_core::sha256(query.as_bytes());
    Ok(RefinementProof {
        pass: pass.into(),
        query,
        certificate_format: "Alethe".into(),
        hash,
    })
}

/// Convert a codegen [`PassProof`] into a [`RefinementProof`].
pub fn from_pass_proof(p: &PassProof) -> RefinementProof {
    RefinementProof {
        pass: p.pass.into(),
        query: p.query.clone(),
        certificate_format: "Alethe".into(),
        hash: p.hash(),
    }
}
