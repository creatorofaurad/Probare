//! Refinement proof chain types in the trusted computing base.
//!
//! Represents deterministic, cryptographically linked refinement proofs across
//! compilation stages (`Source -> MIR -> Optimized MIR -> Machine Code -> ELF`).
//! Every step carries canonical SHA-256 digests of its input IR, output IR, SMT
//! equivalence query, and optional external proof certificate (DRAT, LRAT,
//! Alethe, or LSP), enabling offline verification inside `probare-verify`.

use std::fmt;

use crate::sha256::{sha256, Sha256};

/// Compilation or optimization pass covered by a single [`RefinementStep`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RefinementStage {
    /// Lowering from verified source IR into SSA Mid-Level IR (MIR).
    SourceToMir,
    /// Constant folding and constant propagation pass.
    ConstProp,
    /// Dead code elimination pass.
    DeadCodeElim,
    /// Loop invariant code motion pass.
    Licm,
    /// Strength reduction pass.
    StrengthReduce,
    /// SIMD auto-vectorization pass.
    Vectorize,
    /// Function inlining pass.
    Inline,
    /// Target ISA instruction selection pass.
    InstructionSelect,
    /// Register allocation (including spills/fills) pass.
    RegisterAlloc,
    /// Instruction scheduling pass.
    InstructionSchedule,
    /// Final ELF object/executable emission.
    ElfEmit,
    /// Custom user-defined refinement pass.
    Custom(String),
}

impl RefinementStage {
    /// Returns a stable canonical ASCII tag for deterministic hashing and serialization.
    pub fn as_str(&self) -> &str {
        match self {
            Self::SourceToMir => "source_to_mir",
            Self::ConstProp => "const_prop",
            Self::DeadCodeElim => "dead_code_elim",
            Self::Licm => "licm",
            Self::StrengthReduce => "strength_reduce",
            Self::Vectorize => "vectorize",
            Self::Inline => "inline",
            Self::InstructionSelect => "instruction_select",
            Self::RegisterAlloc => "register_alloc",
            Self::InstructionSchedule => "instruction_schedule",
            Self::ElfEmit => "elf_emit",
            Self::Custom(name) => name.as_str(),
        }
    }
}

impl fmt::Display for RefinementStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Format of an independently checkable UNSAT proof certificate attached to a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum CertificateFormat {
    /// No external proof certificate attached (consensus SMT query only).
    None = 0,
    /// DRAT clausal proof format.
    Drat = 1,
    /// LRAT indexed clausal proof format.
    Lrat = 2,
    /// Alethe SMT proof format (cvc5 / veriT / Carcara).
    Alethe = 3,
    /// Leibniz/Probare Linear Proof Stream (LSP) format.
    Lsp = 4,
}

impl CertificateFormat {
    /// Canonical lowercase identifier for hashing and serialization.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Drat => "drat",
            Self::Lrat => "lrat",
            Self::Alethe => "alethe",
            Self::Lsp => "lsp",
        }
    }
}

impl fmt::Display for CertificateFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A single verified refinement step proving `R` refines `L` under target semantics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefinementStep {
    /// Zero-based sequential index inside the enclosing [`RefinementProof`].
    pub step_index: u32,
    /// Compilation/optimization pass proved by this step.
    pub stage: RefinementStage,
    /// SHA-256 digest of the pre-pass program representation (`L`).
    pub source_ir_sha256: [u8; 32],
    /// SHA-256 digest of the post-pass program representation (`R`).
    pub target_ir_sha256: [u8; 32],
    /// SMT-LIB2 logic tag expected for the refinement query (e.g. `"QF_BV"`, `"QF_ABV"`).
    pub smt_logic: String,
    /// Canonical SHA-256 digest of `smt_query`.
    pub smt_query_sha256: [u8; 32],
    /// Complete SMT-LIB2 refinement query proving `Pre_L -> Pre_R && Post_R -> Post_L`.
    pub smt_query: String,
    /// Format of any attached proof certificate.
    pub certificate_format: CertificateFormat,
    /// SHA-256 digest of the attached proof certificate (`[0; 32]` if `CertificateFormat::None`).
    pub certificate_sha256: [u8; 32],
    /// Whether all 5 Pantheon solvers unanimously returned `unsat` on this refinement step.
    pub pantheon_proved: bool,
}

impl RefinementStep {
    /// Constructs a new [`RefinementStep`] and computes `smt_query_sha256` deterministically.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        step_index: u32,
        stage: RefinementStage,
        source_ir_sha256: [u8; 32],
        target_ir_sha256: [u8; 32],
        smt_logic: impl Into<String>,
        smt_query: impl Into<String>,
        certificate_format: CertificateFormat,
        certificate_sha256: [u8; 32],
        pantheon_proved: bool,
    ) -> Self {
        let query = smt_query.into();
        let smt_query_sha256 = sha256(query.as_bytes());
        Self {
            step_index,
            stage,
            source_ir_sha256,
            target_ir_sha256,
            smt_logic: smt_logic.into(),
            smt_query_sha256,
            smt_query: query,
            certificate_format,
            certificate_sha256,
            pantheon_proved,
        }
    }

    /// Computes a domain-separated canonical SHA-256 digest committing to every field of this step.
    pub fn step_digest(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"PROBARE_REFINEMENT_STEP_V1");
        h.update(&self.step_index.to_be_bytes());
        h.update_framed(self.stage.as_str().as_bytes());
        h.update(&self.source_ir_sha256);
        h.update(&self.target_ir_sha256);
        h.update_framed(self.smt_logic.as_bytes());
        h.update(&self.smt_query_sha256);
        h.update(&[self.certificate_format as u8]);
        h.update(&self.certificate_sha256);
        h.update(&[u8::from(self.pantheon_proved)]);
        h.finalize()
    }
}

/// Errors encountered when validating or composing a [`RefinementProof`] chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefinementChainError {
    /// A refinement chain must contain at least one step.
    EmptyChain,
    /// Step indices are not strictly consecutive `0..steps.len()`.
    NonSequentialIndex {
        /// Expected index.
        expected: u32,
        /// Observed index.
        actual: u32,
    },
    /// A step's `source_ir_sha256` does not match the preceding representation's digest.
    BrokenLink {
        /// Index of the step whose source digest failed to link.
        step_index: u32,
        /// Expected digest (initial `source_sha256` or previous step's `target_ir_sha256`).
        expected: [u8; 32],
        /// Observed `source_ir_sha256` on the step.
        actual: [u8; 32],
    },
    /// The final step's `target_ir_sha256` does not match the chain's `artifact_sha256`.
    ArtifactDigestMismatch {
        /// Declared chain `artifact_sha256`.
        expected: [u8; 32],
        /// Final step's `target_ir_sha256`.
        actual: [u8; 32],
    },
    /// A step's `smt_query` does not match its declared `smt_query_sha256`.
    QueryDigestMismatch {
        /// Index of the corrupted step.
        step_index: u32,
    },
    /// Two chains being composed do not share the same policy digest.
    PolicyMismatch,
    /// Two chains being composed do not connect (`lhs.artifact_sha256 != rhs.source_sha256`).
    CompositionBoundaryMismatch,
    /// One or more steps were not proved by the 5-solver Pantheon.
    UnprovedStep {
        /// First unproved step index.
        step_index: u32,
    },
    /// The stored `composed_sha256` does not match the recomputed digest.
    ComposedDigestMismatch {
        /// Stored digest.
        expected: [u8; 32],
        /// Recomputed digest.
        actual: [u8; 32],
    },
}

impl fmt::Display for RefinementChainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyChain => write!(f, "refinement proof chain is empty"),
            Self::NonSequentialIndex { expected, actual } => {
                write!(
                    f,
                    "non-sequential refinement step index: expected {expected}, got {actual}"
                )
            }
            Self::BrokenLink { step_index, .. } => {
                write!(f, "broken IR hash link at refinement step {step_index}")
            }
            Self::ArtifactDigestMismatch { .. } => {
                write!(
                    f,
                    "final refinement target digest does not match artifact_sha256"
                )
            }
            Self::QueryDigestMismatch { step_index } => {
                write!(
                    f,
                    "SMT query SHA-256 mismatch at refinement step {step_index}"
                )
            }
            Self::PolicyMismatch => write!(
                f,
                "cannot compose refinement proofs with different policies"
            ),
            Self::CompositionBoundaryMismatch => {
                write!(
                    f,
                    "cannot compose refinement proofs: artifact digest != next source digest"
                )
            }
            Self::UnprovedStep { step_index } => {
                write!(f, "refinement step {step_index} is not Pantheon-proved")
            }
            Self::ComposedDigestMismatch { .. } => {
                write!(f, "refinement proof composed_sha256 does not match steps")
            }
        }
    }
}

impl std::error::Error for RefinementChainError {}

/// Composed end-to-end refinement proof chain linking source IR to emitted machine code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefinementProof {
    /// SHA-256 digest of the original verified source program/IR.
    pub source_sha256: [u8; 32],
    /// SHA-256 digest of the final output artifact (e.g., ELF machine code).
    pub artifact_sha256: [u8; 32],
    /// SHA-256 digest of the policy TOML governing the verification/refinement.
    pub policy_sha256: [u8; 32],
    /// Ordered sequence of refinement steps from `source_sha256` to `artifact_sha256`.
    pub steps: Vec<RefinementStep>,
    /// Canonical SHA-256 digest committing to the entire chain (embedded in `.pch` v3).
    pub composed_sha256: [u8; 32],
}

impl RefinementProof {
    /// Creates an empty [`RefinementProof`] anchored at `source_sha256` and `policy_sha256`.
    pub fn new(source_sha256: [u8; 32], policy_sha256: [u8; 32]) -> Self {
        let mut proof = Self {
            source_sha256,
            artifact_sha256: source_sha256,
            policy_sha256,
            steps: Vec::new(),
            composed_sha256: [0u8; 32],
        };
        proof.composed_sha256 = proof.compute_composed_digest();
        proof
    }

    /// Appends a refinement step whose `source_ir_sha256` matches the current frontier,
    /// updates `artifact_sha256`, and recomputes `composed_sha256`.
    pub fn push_step(&mut self, mut step: RefinementStep) -> Result<(), RefinementChainError> {
        let expected_src = self.artifact_sha256;
        if step.source_ir_sha256 != expected_src {
            return Err(RefinementChainError::BrokenLink {
                step_index: self.steps.len() as u32,
                expected: expected_src,
                actual: step.source_ir_sha256,
            });
        }
        let actual_query_hash = sha256(step.smt_query.as_bytes());
        if actual_query_hash != step.smt_query_sha256 {
            return Err(RefinementChainError::QueryDigestMismatch {
                step_index: self.steps.len() as u32,
            });
        }
        step.step_index = self.steps.len() as u32;
        self.artifact_sha256 = step.target_ir_sha256;
        self.steps.push(step);
        self.composed_sha256 = self.compute_composed_digest();
        Ok(())
    }

    /// Computes the deterministic SHA-256 digest over the chain header and every step digest.
    pub fn compute_composed_digest(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"PROBARE_REFINEMENT_CHAIN_V1");
        h.update(&self.source_sha256);
        h.update(&self.artifact_sha256);
        h.update(&self.policy_sha256);
        h.update(&(self.steps.len() as u64).to_be_bytes());
        for step in &self.steps {
            h.update(&step.step_digest());
        }
        h.finalize()
    }

    /// Validates structural continuity, query integrity, composed digest, and Pantheon proof flags.
    pub fn validate_chain(&self) -> Result<(), RefinementChainError> {
        if self.steps.is_empty() {
            return Err(RefinementChainError::EmptyChain);
        }

        let mut expected_src = self.source_sha256;
        for (idx, step) in self.steps.iter().enumerate() {
            let expected_idx = idx as u32;
            if step.step_index != expected_idx {
                return Err(RefinementChainError::NonSequentialIndex {
                    expected: expected_idx,
                    actual: step.step_index,
                });
            }
            if step.source_ir_sha256 != expected_src {
                return Err(RefinementChainError::BrokenLink {
                    step_index: expected_idx,
                    expected: expected_src,
                    actual: step.source_ir_sha256,
                });
            }
            if sha256(step.smt_query.as_bytes()) != step.smt_query_sha256 {
                return Err(RefinementChainError::QueryDigestMismatch {
                    step_index: expected_idx,
                });
            }
            if !step.pantheon_proved {
                return Err(RefinementChainError::UnprovedStep {
                    step_index: expected_idx,
                });
            }
            expected_src = step.target_ir_sha256;
        }

        if expected_src != self.artifact_sha256 {
            return Err(RefinementChainError::ArtifactDigestMismatch {
                expected: self.artifact_sha256,
                actual: expected_src,
            });
        }

        let recomputed = self.compute_composed_digest();
        if recomputed != self.composed_sha256 {
            return Err(RefinementChainError::ComposedDigestMismatch {
                expected: self.composed_sha256,
                actual: recomputed,
            });
        }

        Ok(())
    }

    /// Returns `true` iff [`Self::validate_chain`] succeeds.
    pub fn is_end_to_end_proved(&self) -> bool {
        self.validate_chain().is_ok()
    }

    /// Composes two adjacent refinement chains (`self: A -> B`, `next: B -> C`) into `A -> C`.
    pub fn compose(&self, next: &Self) -> Result<Self, RefinementChainError> {
        self.validate_chain()?;
        next.validate_chain()?;
        if self.policy_sha256 != next.policy_sha256 {
            return Err(RefinementChainError::PolicyMismatch);
        }
        if self.artifact_sha256 != next.source_sha256 {
            return Err(RefinementChainError::CompositionBoundaryMismatch);
        }

        let mut combined = Self::new(self.source_sha256, self.policy_sha256);
        for step in &self.steps {
            combined.push_step(step.clone())?;
        }
        for step in &next.steps {
            combined.push_step(step.clone())?;
        }
        Ok(combined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_refinement_chain_push_validate_and_compose() {
        let h_src = sha256(b"int add(int a, int b) { return a + b; }");
        let h_mir = sha256(b"mir: add(a, b)");
        let h_opt = sha256(b"opt_mir: add(a, b)");
        let h_elf = sha256(b"elf: add");
        let h_pol = sha256(b"[policy]\nmemory_safety = \"no-overflow\"\n");

        let mut chain_a = RefinementProof::new(h_src, h_pol);
        let s0 = RefinementStep::new(
            0,
            RefinementStage::SourceToMir,
            h_src,
            h_mir,
            "QF_BV",
            "(set-logic QF_BV)(check-sat)",
            CertificateFormat::Alethe,
            sha256(b"proof0"),
            true,
        );
        assert!(chain_a.push_step(s0).is_ok());
        assert!(chain_a.validate_chain().is_ok());

        let mut chain_b = RefinementProof::new(h_mir, h_pol);
        let s1 = RefinementStep::new(
            0,
            RefinementStage::ConstProp,
            h_mir,
            h_opt,
            "QF_BV",
            "(set-logic QF_BV)(check-sat)",
            CertificateFormat::Drat,
            sha256(b"proof1"),
            true,
        );
        let s2 = RefinementStep::new(
            1,
            RefinementStage::ElfEmit,
            h_opt,
            h_elf,
            "QF_BV",
            "(set-logic QF_BV)(check-sat)",
            CertificateFormat::Lsp,
            sha256(b"proof2"),
            true,
        );
        assert!(chain_b.push_step(s1).is_ok());
        assert!(chain_b.push_step(s2).is_ok());

        let composed = match chain_a.compose(&chain_b) {
            Ok(c) => c,
            Err(e) => panic!("compose failed: {e}"),
        };
        assert_eq!(composed.steps.len(), 3);
        assert_eq!(composed.source_sha256, h_src);
        assert_eq!(composed.artifact_sha256, h_elf);
        assert!(composed.is_end_to_end_proved());
    }

    #[test]
    fn test_refinement_chain_detects_tampering() {
        let h_src = sha256(b"src");
        let h_dst = sha256(b"dst");
        let h_pol = sha256(b"pol");
        let mut chain = RefinementProof::new(h_src, h_pol);
        let s0 = RefinementStep::new(
            0,
            RefinementStage::InstructionSelect,
            h_src,
            h_dst,
            "QF_BV",
            "(check-sat)",
            CertificateFormat::None,
            [0u8; 32],
            true,
        );
        assert!(chain.push_step(s0).is_ok());
        chain.steps[0].smt_query.push_str(" ; tampered");
        assert_eq!(
            chain.validate_chain(),
            Err(RefinementChainError::QueryDigestMismatch { step_index: 0 })
        );
    }
}
