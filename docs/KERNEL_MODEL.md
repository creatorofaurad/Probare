# Whole-Kernel Verification Model (`probare-kernel`)

`probare-kernel` scales formal verification to 40M-LoC operating system kernels (e.g., Linux) through modular translation-unit decomposition, assume/guarantee interface contracts, parallel per-module verification, and content-addressed incremental caching.

---

## 1. Module Extraction & Dependency DAG (`module_extract.rs`)

- **Granularity**: Each `.c` (and referenced `.h`) file is modeled as one `Module`.
- **Iterative Tree Traversal**: `extract(root)` walks arbitrarily deep directory hierarchies using an explicit `Vec<PathBuf>` workstack (zero host stack recursion).
- **Extracted Metadata**:
  - `exports`: Linux `EXPORT_SYMBOL`, `EXPORT_SYMBOL_GPL`, `EXPORT_SYMBOL_NS` symbols plus non-`static` C function definitions parsed via `probare-c-frontend`.
  - `structs`: Record tag definitions (`struct kmem_cache`, `struct sk_buff`, etc.).
  - `globals`: File-scope variables and external declarations.
  - `includes`: `#include "..."` and `#include <...>` dependency targets.
- **Topological Scheduling & Cycle Detection**: `resolve_edges()` maps include dependencies to directed edges (`includer -> included`), `topo_order()` computes an iterative Kahn ordering, `cyclic_modules()` flags any non-DAG cycles, and `dag_hash()` seals the entire DAG into a 32-byte SHA-256 digest for `.pch` v3.

---

## 2. Assume/Guarantee Interface Contracts (`interface.rs`)

Each module exports an `InterfaceContract { module, assumes, guarantees, public_fns }`:
- **Assumes**: Preconditions on imported headers/globals (`dep_valid_*`, `global_aligned_*`).
- **Guarantees**: Postconditions established for every exported symbol and struct invariant (`safe_export_*`, `struct_wf_*`).
- **Composition Check**: `check_composition(a, b)` emits SMT-LIB2 entailment assertions:
  ```smt2
  (assert (=> guarantee_a assume_b))
  ```
  Composition succeeds iff every required assumption of module `B` is discharged by module `A`'s proven guarantees.

---

## 3. Kernel-Specific Memory & Concurrency Models (`probare-ir::kernel`)

Per-module verification integrates eight domain-specific kernel models:
1. **Page Tables (`page_table`)**: Multi-level P5D/P4D/PUD/PMD/PTE walk validity and alignment.
2. **Slab Allocator (`slab`)**: SLUB/SLAB freelist integrity, object size bounds, double-free & UAF tracking.
3. **Vmalloc (`vmalloc`)**: Non-contiguous virtual range mapping and guard-page checks.
4. **Memory Ordering (`ordering`)**: LKMM acquire/release/mb barrier semantics.
5. **RCU (`rcu`)**: Paired `rcu_read_lock()`/`rcu_read_unlock()` sections and grace-period progress.
6. **Per-CPU (`percpu`)**: Preemption/IRQ-disabled discipline around per-CPU accesses.
7. **Locks (`locks`)**: Lock-class hierarchy ordering preventing AB-BA deadlocks.
8. **Interrupts (`irq`)**: Non-reentrancy and `preempt_count` non-negativity invariants.

---

## 4. Whole-Kernel Global Invariants (`compose.rs`)

`compose(&contracts)` synthesizes cross-module entailment queries together with three top-level global kernel invariants:
- `(assert page_tables_consistent)`
- `(assert slab_intact)`
- `(assert rcu_progressing)`

The top-level soundness claim states: for all valid inputs at kernel entry points (syscalls, IRQs, DMA), every enabled policy obligation and global invariant holds, sealed into `kernel.pch`.

---

## 5. Parallel Execution, Caching & Incremental Re-Verification (`scale.rs`, `verify_module.rs`)

- **Target Scale**: 40M LoC -> ~100K functions -> ~500K verification obligations on a 64-core host.
- **Embarrassingly Parallel Workers**: `verify_all` partitions modules across `std::thread::scope` workers with zero external runtime dependencies while preserving deterministic result ordering.
- **Content-Addressed Cache**: `CacheKey = (sha256(fn_src), sha256(policy_toml), solver_version)`. Any bump to solver version, policy, or function body automatically invalidates stale entries.
- **Per-Obligation GC**: `ScaleManager::gc(max_entries)` bounds RAM consumption via FIFO eviction after verdicts are recorded.
- **Incremental Mode**: `verify_module::incremental(paths, changed, policy)` re-verifies strictly the modified set (target: typical kernel patch of `< 100` functions completes in `< 30` minutes).
