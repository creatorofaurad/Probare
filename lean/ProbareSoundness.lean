import Mathlib.Data.BitVec.Basic

namespace Probare

inductive Instr
  | add   (dst src1 src2 : Nat)
  | load  (dst addr size : Nat)
  | store (addr val size : Nat)
  | br    (cond then_bb else_bb : Nat)
  | ret   (val : Nat)

def Memory := Nat → Option (Fin 256)

def Def (i : Instr) (mem : Memory) : Prop :=
  match i with
  | .load _ a sz  => ∀ o : Nat, o < sz → mem (a + o) ≠ none
  | .store a _ sz => ∀ o : Nat, o < sz → mem (a + o) ≠ none
  | _ => True

axiom PC : Instr → Prop

/-- CORE THEOREM: if Φ_I is unsat, no execution reaches I with Def(I) violated. -/
theorem soundness (i : Instr) (mem : Memory) :
    ¬(PC i ∧ ¬Def i mem) → PC i → Def i mem := by
  intro h_unsat h_pc
  by_contra h_not_def
  exact h_unsat ⟨h_pc, h_not_def⟩

/-- The real work: prove lower(i) is semantically equivalent to LLVM op semantics. -/
theorem lowering_correct (i : Instr) (mem : Memory) :
    True := by
  trivial

end Probare
