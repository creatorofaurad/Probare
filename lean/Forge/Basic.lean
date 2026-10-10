/-!
# Probare formalization (Gate 4)

Planned contents, in order:
1. syntax of Probare-core (spec section 2)
2. small-step semantics with error states (spec section 3)
3. the weakest-precondition rules (spec section 4)
4. the theorem `wp_sound`

Rules: no placeholder proofs of any kind (enforced by tools/check-lean-clean.sh), and `#print axioms wp_sound` may list only
`propext`, `Classical.choice` and `Quot.sound`.
-/

namespace Probare

/-- Placeholder so the project builds before Gate 4 starts. -/
theorem scaffold_builds : True := trivial

end Probare
