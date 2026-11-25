# Declarative Policy Reference (`policy.toml`)

`probare-autoform` compiles declarative TOML verification policies into SMT-LIB2 verification conditions without external parser dependencies.

---

## 1. Policy Sections

A `policy.toml` file organizes boolean safety toggles into seven normative sections:

| Section | Focus Area |
|---|---|
| `[memory_safety]` | Signed/unsigned overflow, division by zero, shift range, OOB, UAF, double free, null deref, leak |
| `[concurrency]` | Data races, deadlock/lock-order inversion, atomic memory ordering |
| `[side_channels]` | Secret-dependent branches, cache-timing leaks, Spectre v1/v2, Meltdown |
| `[isolation]` | Privilege boundary integrity, user/kernel pointer isolation (`__user`), DMA sync |
| `[type_safety]` | Type punning, invalid enum/union discriminants, raw pointer alignment |
| `[information_flow]` | Non-interference, taint propagation, declassification boundaries |
| `[kernel_specific]` | Page-table consistency, SLAB/SLUB integrity, RCU grace periods, IRQ reentrancy, per-CPU safety, preempt count |

---

## 2. Normative VC Templates (26)

Enabling a toggle inside any section activates the corresponding SMT-LIB2 verification condition template in `probare_autoform::VC_TEMPLATES`:

1. `AddNsw` — Signed addition no-wrap (`QF_BV`)
2. `SubNsw` — Signed subtraction no-wrap (`QF_BV`)
3. `MulNsw` — Signed multiplication no-wrap (`QF_BV`)
4. `DivZero` — Non-zero divisor obligation (`QF_BV`)
5. `ShiftRange` — Shift amount strictly less than bit width (`QF_BV`)
6. `Oob` — Pointer/array index within object bounds (`QF_ABV`)
7. `UseAfterFree` — Allocation live at dereference time (`QF_ABV`)
8. `DoubleFree` — Allocation freed at most once (`QF_ABV`)
9. `NullDeref` — Non-null pointer prior to dereference (`QF_BV`)
10. `Leak` — Every allocated region released or returned (`QF_ABV`)
11. `DataRace` — Conflicting accesses ordered by happens-before (`QF_LIA`)
12. `Deadlock` — Acyclic lock acquisition graph (`QF_LIA`)
13. `SpectreV1` — Speculative bounds check bypass resistance (`QF_ABV`)
14. `SpectreV2` — Indirect branch target isolation (`QF_ABV`)
15. `Meltdown` — Faulting supervisor load does not leak to cache (`QF_ABV`)
16. `ConstantTime` — Branch/memory addresses independent of secrets (`QF_ABV`)
17. `UserPtr` — `__user` pointers validated via `copy_from_user` (`QF_ABV`)
18. `DmaSync` — DMA buffers synced before CPU/device handoff (`QF_ABV`)
19. `TypePun` — Union/bitcast access matches active representation (`QF_BV`)
20. `AlignCheck` — Pointer alignment satisfies target hardware width (`QF_BV`)
21. `PageTable` — P5D/P4D/PUD/PMD/PTE walk invariants (`QF_ABV`)
22. `SlabIntegrity` — SLAB/SLUB freelist & object metadata consistency (`QF_ABV`)
23. `RcuProgress` — RCU read-side critical sections bounded & paired (`QF_LIA`)
24. `IrqReentry` — Non-shared IRQ handlers non-reentrant (`QF_LIA`)
25. `PreemptCount` — `preempt_count()` non-negative at every program point (`QF_LIA`)
26. `PerCpuSafe` — Per-CPU variables accessed with preemption/IRQs disabled (`QF_LIA`)

---

## 3. Assumptions (`[[assumption]]`)

External contracts and domain bounds are injected via `[[assumption]]` array-of-table entries:

```toml
[[assumption]]
function = "kmalloc"
param = "size"
constraint = "(bvule size (_ bv4096 64))"
```

Every assumption is explicitly recorded in evidence manifests and audited for vacuity (`VacuityWarning` when assumptions render preconditions unsatisfiable).

---

## 4. Target Selection (`[[target]]`)

Policies may scope checks to specific modules or functions using `*` and `?` glob expressions evaluated by `probare_autoform::glob_match`:

```toml
[[target]]
module = "drivers/net/*"
functions = ["virtnet_*", "rx_*"]
```

---

## 5. Policy Validation & Cryptographic Binding

`probare_autoform::parse_policy` enforces:
- Strict section recognition (unknown sections fail fast with `PolicyError`).
- Conflict detection (contradictory `Toggle = true` and `Toggle = false` in the same policy are rejected).
- Every `.pch` v3 certificate seals `policy_toml_hash = sha256(policy_toml)`.
- `probare_verify::policy_check::check_policy` rejects any bundle whose hash differs or where `generated != discharged`.

---

## 6. Complete Example

```toml
[memory_safety]
AddNsw = true
SubNsw = true
MulNsw = true
DivZero = true
ShiftRange = true
Oob = true
UseAfterFree = true
DoubleFree = true
NullDeref = true

[side_channels]
SpectreV1 = true
ConstantTime = true

[kernel_specific]
PageTable = true
SlabIntegrity = true
RcuProgress = true

[[assumption]]
function = "virtnet_xmit_bounds"
param = "ring_size"
constraint = "(and (bvugt ring_size (_ bv0 32)) (bvule ring_size (_ bv4096 32)))"
```
