//! Mutation testing framework for injecting defects into the verifier.
//!
//! When compiled without the `mutation` feature, `mutant!` unconditionally
//! expands to the correct expression, introducing zero runtime or binary overhead.
//!
//! When compiled with `--features mutation`, `mutant!` checks the `PROBARE_MUTANT`
//! environment variable to activate a specific mutant at runtime.

/// Information describing a registered verifier mutant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MutantInfo {
    /// Unique mutant identifier (e.g., "M01").
    pub id: &'static str,
    /// Component where the mutant is located (e.g., "probare-vcgen").
    pub component: &'static str,
    /// Short human description of the defect.
    pub description: &'static str,
    /// Source file and approximate line number.
    pub location: &'static str,
    /// Primary canary or test suite expected to kill this mutant.
    pub killer_suite: &'static str,
}

/// Helper to check if a specific mutant is active.
#[inline]
pub fn is_mutant_active(id: &str) -> bool {
    #[cfg(feature = "mutation")]
    {
        if let Ok(active) = std::env::var("PROBARE_MUTANT") {
            // Support comma-separated list of active mutants (e.g. "M01,M02,M03")
            active.split(',').any(|m| m.trim() == id)
        } else {
            false
        }
    }
    #[cfg(not(feature = "mutation"))]
    {
        let _ = id;
        false
    }
}

/// Feature-off pass-through used by `mutant!`. The indirection defeats clippy's
/// constant-folding, so `mutant!(id, buggy, false)` no longer collapses to a
/// literal `false` (avoiding `eq_op` / `nonminimal_bool` under `-D warnings`).
#[inline(always)]
pub fn mutant_off<T>(correct: T) -> T {
    correct
}

/// Defect injection macro.
///
/// Under `#[cfg(not(feature = "mutation"))]`, expands to `mutant_off($correct_expr)`.
/// Under `#[cfg(feature = "mutation")]`, evaluates `$buggy_expr` if the mutant `$id` is active,
/// otherwise `$correct_expr`.
#[macro_export]
macro_rules! mutant {
    ($id:expr, $buggy:expr, $correct:expr) => {{
        #[cfg(feature = "mutation")]
        {
            if $crate::mutation::is_mutant_active($id) {
                $buggy
            } else {
                $correct
            }
        }
        #[cfg(not(feature = "mutation"))]
        {
            $crate::mutation::mutant_off($correct)
        }
    }};
}

/// Master registry of all known verifier mutants M01..M299 (Lane H slice,
/// including the shared M01..M71 base). Lane G's M300..M399 slice lives in
/// `mutation_g.rs`; use `all_mutants()` for the unified view.
pub const MUTANTS: &[MutantInfo] = &[
    MutantInfo {
        id: "M01",
        component: "probare-vcgen",
        description: "Sequential substitution in call postconditions",
        location: "crates/probare-vcgen/src/generator.rs:215",
        killer_suite: "conformance:005",
    },
    MutantInfo {
        id: "M02",
        component: "probare-vcgen",
        description: "Sequential substitution in call precondition safety",
        location: "crates/probare-vcgen/src/generator.rs:242",
        killer_suite: "conformance:225",
    },
    MutantInfo {
        id: "M03",
        component: "probare-vcgen",
        description: "Sequential substitution in call preconditions",
        location: "crates/probare-vcgen/src/generator.rs:232",
        killer_suite: "conformance:005",
    },
    MutantInfo {
        id: "M04",
        component: "probare-vcgen",
        description: "Reverse argument order in call precondition instantiation",
        location: "crates/probare-vcgen/src/generator.rs:230",
        killer_suite: "conformance:004",
    },
    MutantInfo {
        id: "M05",
        component: "probare-vcgen",
        description: "Reverse argument order in call postcondition instantiation",
        location: "crates/probare-vcgen/src/generator.rs:210",
        killer_suite: "conformance:004",
    },
    MutantInfo {
        id: "M06",
        component: "probare-vcgen",
        description: "Drop callee precondition check entirely",
        location: "crates/probare-vcgen/src/generator.rs:235",
        killer_suite: "conformance:005",
    },
    MutantInfo {
        id: "M07",
        component: "probare-vcgen",
        description: "Drop callee postcondition assumption on return value",
        location: "crates/probare-vcgen/src/generator.rs:218",
        killer_suite: "conformance:006",
    },
    MutantInfo {
        id: "M08",
        component: "probare-vcgen",
        description: "Add forall over return symbol in call WP postconditions",
        location: "crates/probare-vcgen/src/generator.rs:222",
        killer_suite: "conformance:006",
    },
    MutantInfo {
        id: "M09",
        component: "probare-vcgen",
        description: "Invert loop invariant initiation (not Inv at entry)",
        location: "crates/probare-vcgen/src/generator.rs:608",
        killer_suite: "conformance:212",
    },
    MutantInfo {
        id: "M10",
        component: "probare-vcgen",
        description: "Drop loop invariant initiation check",
        location: "crates/probare-vcgen/src/generator.rs:600",
        killer_suite: "conformance:212",
    },
    MutantInfo {
        id: "M11",
        component: "probare-vcgen",
        description: "Drop loop invariant consecution check",
        location: "crates/probare-vcgen/src/generator.rs:675",
        killer_suite: "conformance:007",
    },
    MutantInfo {
        id: "M12",
        component: "probare-vcgen",
        description: "Drop loop decreases non-negative check",
        location: "crates/probare-vcgen/src/generator.rs:652",
        killer_suite: "conformance:226",
    },
    MutantInfo {
        id: "M13",
        component: "probare-vcgen",
        description: "Drop loop decreases strict decrease check",
        location: "crates/probare-vcgen/src/generator.rs:670",
        killer_suite: "conformance:215",
    },
    MutantInfo {
        id: "M14",
        component: "probare-vcgen",
        description: "Weak decreases check (<= instead of <)",
        location: "crates/probare-vcgen/src/generator.rs:672",
        killer_suite: "conformance:234",
    },
    MutantInfo {
        id: "M15",
        component: "probare-vcgen",
        description: "Drop invariant from loop exit hypothesis",
        location: "crates/probare-vcgen/src/generator.rs:685",
        killer_suite: "conformance:214",
    },
    MutantInfo {
        id: "M16",
        component: "probare-vcgen",
        description: "Drop loop termination condition from loop exit hypothesis",
        location: "crates/probare-vcgen/src/generator.rs:687",
        killer_suite: "conformance:214",
    },
    MutantInfo {
        id: "M17",
        component: "probare-vcgen",
        description: "Do not havoc modified outer loop variables",
        location: "crates/probare-vcgen/src/generator.rs:680",
        killer_suite: "conformance:114",
    },
    MutantInfo {
        id: "M18",
        component: "probare-vcgen",
        description: "Drop function precondition hypothesis from caller body VCs",
        location: "crates/probare-vcgen/src/generator.rs:770",
        killer_suite: "conformance:210",
    },
    MutantInfo {
        id: "M19",
        component: "probare-vcgen",
        description: "Invert if-statement condition branch formulas",
        location: "crates/probare-vcgen/src/generator.rs:390",
        killer_suite: "conformance:104",
    },
    MutantInfo {
        id: "M20",
        component: "probare-vcgen",
        description: "Drop else-branch from if-statement WP",
        location: "crates/probare-vcgen/src/generator.rs:398",
        killer_suite: "conformance:230",
    },
    MutantInfo {
        id: "M21",
        component: "probare-vcgen",
        description: "Drop array index bounds check on assignment",
        location: "crates/probare-vcgen/src/generator.rs:340",
        killer_suite: "conformance:229",
    },
    MutantInfo {
        id: "M22",
        component: "probare-vcgen",
        description: "Off-by-one in array index upper bound check (<= instead of <)",
        location: "crates/probare-ir/src/predicates.rs:169",
        killer_suite: "conformance:228",
    },
    MutantInfo {
        id: "M23",
        component: "probare-vcgen",
        description: "Drop array index non-negative lower bound check",
        location: "crates/probare-ir/src/predicates.rs:168",
        killer_suite: "equivalent:docs/mutation_equivalents.md",
    },
    MutantInfo {
        id: "M24",
        component: "probare-vcgen",
        description: "Drop divisor non-zero safety check on division",
        location: "crates/probare-ir/src/predicates.rs:104",
        killer_suite: "conformance:110",
    },
    MutantInfo {
        id: "M25",
        component: "probare-vcgen",
        description: "Drop divisor non-zero safety check on remainder",
        location: "crates/probare-ir/src/predicates.rs:125",
        killer_suite: "conformance:231",
    },
    MutantInfo {
        id: "M26",
        component: "probare-vcgen",
        description: "Drop signed MIN / -1 overflow check on division",
        location: "crates/probare-ir/src/predicates.rs:108",
        killer_suite: "conformance:232",
    },
    MutantInfo {
        id: "M27",
        component: "probare-vcgen",
        description: "Drop signed MIN / -1 overflow check on remainder",
        location: "crates/probare-ir/src/predicates.rs:129",
        killer_suite: "conformance:233",
    },
    MutantInfo {
        id: "M28",
        component: "probare-vcgen",
        description: "Drop addition overflow check",
        location: "crates/probare-ir/src/predicates.rs:30",
        killer_suite: "conformance:112",
    },
    MutantInfo {
        id: "M29",
        component: "probare-vcgen",
        description: "Drop subtraction underflow check",
        location: "crates/probare-ir/src/predicates.rs:50",
        killer_suite: "conformance:109",
    },
    MutantInfo {
        id: "M30",
        component: "probare-vcgen",
        description: "Drop multiplication overflow check",
        location: "crates/probare-ir/src/predicates.rs:75",
        killer_suite: "conformance:235",
    },
    MutantInfo {
        id: "M31",
        component: "probare-vcgen",
        description: "Drop unary negation MIN overflow check",
        location: "crates/probare-ir/src/predicates.rs:138",
        killer_suite: "conformance:003",
    },
    MutantInfo {
        id: "M32",
        component: "probare-vcgen",
        description: "Treat old(p) as p in callee postconditions (provably equivalent)",
        location: "crates/probare-vcgen/src/generator.rs:212",
        killer_suite: "equivalent:docs/mutation_equivalents.md",
    },
    MutantInfo {
        id: "M33",
        component: "probare-vcgen",
        description: "Drop shift amount upper bound check",
        location: "crates/probare-ir/src/predicates.rs:152",
        killer_suite: "conformance:236",
    },
    MutantInfo {
        id: "M34",
        component: "probare-vcgen",
        description: "Drop shift amount non-negative check for signed RHS",
        location: "crates/probare-ir/src/predicates.rs:148",
        killer_suite: "equivalent:docs/mutation_equivalents.md",
    },
    MutantInfo {
        id: "M35",
        component: "probare-vcgen",
        description: "Drop narrowing cast upper bound check",
        location: "crates/probare-ir/src/predicates.rs:193",
        killer_suite: "conformance:220",
    },
    MutantInfo {
        id: "M36",
        component: "probare-vcgen",
        description: "Drop narrowing cast lower bound check",
        location: "crates/probare-ir/src/predicates.rs:192",
        killer_suite: "conformance:238",
    },
    MutantInfo {
        id: "M37",
        component: "probare-vcgen",
        description: "Assign to array in-place without Store term",
        location: "crates/probare-vcgen/src/generator.rs:330",
        killer_suite: "conformance:240",
    },
    MutantInfo {
        id: "M38",
        component: "probare-vcgen",
        description: "Invert assert statement goal (prove not cond)",
        location: "crates/probare-vcgen/src/generator.rs:416",
        killer_suite: "conformance:227",
    },
    MutantInfo {
        id: "M39",
        component: "probare-vcgen",
        description: "Drop assert statement condition assumption from subsequent WP",
        location: "crates/probare-vcgen/src/generator.rs:420",
        killer_suite: "equivalent:docs/mutation_equivalents.md",
    },
    MutantInfo {
        id: "M40",
        component: "probare-vcgen",
        description: "Drop short-circuit guard from && RHS safety",
        location: "crates/probare-vcgen/src/expr.rs:351",
        killer_suite: "conformance:010",
    },
    MutantInfo {
        id: "M41",
        component: "probare-vcgen",
        description: "Drop short-circuit guard from || RHS safety",
        location: "crates/probare-vcgen/src/expr.rs:357",
        killer_suite: "conformance:239",
    },
    MutantInfo {
        id: "M42",
        component: "probare-vcgen",
        description: "Signed comparison emitted for unsigned types",
        location: "crates/probare-vcgen/src/expr.rs:245",
        killer_suite: "conformance:216",
    },
    MutantInfo {
        id: "M43",
        component: "probare-vcgen",
        description: "Skip inner scan_stmts recursion on Stmt::While",
        location: "crates/probare-vcgen/src/generator.rs:92",
        killer_suite: "conformance:241",
    },
    MutantInfo {
        id: "M44",
        component: "probare-vcgen",
        description: "Drop ensures:post obligation from function exit",
        location: "crates/probare-vcgen/src/generator.rs:740",
        killer_suite: "conformance:113",
    },
    MutantInfo {
        id: "M45",
        component: "probare-vcgen",
        description: "Treat old(x) as x for parameters (provably equivalent)",
        location: "crates/probare-vcgen/src/expr.rs:165",
        killer_suite: "equivalent:docs/mutation_equivalents.md",
    },
    MutantInfo {
        id: "M46",
        component: "probare-smt",
        description: "Emit sat instead of unsat check in smt emitter",
        location: "crates/probare-smt/src/emitter.rs:120",
        killer_suite: "tests:smt",
    },
    MutantInfo {
        id: "M47",
        component: "probare-smt",
        description: "Invert boolean constant true/false emission",
        location: "crates/probare-smt/src/emitter.rs:135",
        killer_suite: "tests:smt",
    },
    MutantInfo {
        id: "M48",
        component: "probare-smt",
        description: "Drop negation in query goal assertion",
        location: "crates/probare-smt/src/emitter.rs:175",
        killer_suite: "tests:smt",
    },
    MutantInfo {
        id: "M49",
        component: "probare-smt",
        description: "Swap bvadd with bvsub in SMT emission",
        location: "crates/probare-smt/src/emitter.rs:80",
        killer_suite: "tests:smt",
    },
    MutantInfo {
        id: "M50",
        component: "probare-smt",
        description: "Emit bvule instead of bvult in SMT emission",
        location: "crates/probare-smt/src/emitter.rs:150",
        killer_suite: "tests:smt",
    },
    MutantInfo {
        id: "M51",
        component: "probare-ir",
        description: "Formula::implies(a, b) lowered as and(a, b)",
        location: "crates/probare-ir/src/formula.rs:65",
        killer_suite: "tests:ir",
    },
    MutantInfo {
        id: "M52",
        component: "probare-ir",
        description: "Formula::and identity returns False instead of True",
        location: "crates/probare-ir/src/formula.rs:40",
        killer_suite: "tests:ir",
    },
    MutantInfo {
        id: "M53",
        component: "probare-ir",
        description: "Formula::or identity returns True instead of False",
        location: "crates/probare-ir/src/formula.rs:55",
        killer_suite: "tests:ir",
    },
    MutantInfo {
        id: "M54",
        component: "probare-ir",
        description: "Formula::negate(negate(x)) returns False",
        location: "crates/probare-ir/src/formula.rs:80",
        killer_suite: "tests:ir",
    },
    MutantInfo {
        id: "M55",
        component: "probare-ir",
        description: "Formula::substitute skips child subformulas",
        location: "crates/probare-ir/src/formula.rs:120",
        killer_suite: "tests:ir",
    },
    MutantInfo {
        id: "M56",
        component: "probare-verdict",
        description: "Proved when only Z3 says Unsat (ignore cvc5)",
        location: "crates/probare-verdict/src/lib.rs:88",
        killer_suite: "tests:verdict",
    },
    MutantInfo {
        id: "M57",
        component: "probare-verdict",
        description: "Proved when only cvc5 says Unsat (ignore Z3)",
        location: "crates/probare-verdict/src/lib.rs:92",
        killer_suite: "tests:verdict",
    },
    MutantInfo {
        id: "M58",
        component: "probare-verdict",
        description: "Refuted without confirmed replay",
        location: "crates/probare-verdict/src/lib.rs:105",
        killer_suite: "tests:verdict",
    },
    MutantInfo {
        id: "M59",
        component: "probare-verdict",
        description: "Aggregate returns Proved when one obligation is Refuted",
        location: "crates/probare-verdict/src/lib.rs:150",
        killer_suite: "tests:verdict",
    },
    MutantInfo {
        id: "M60",
        component: "probare-driver",
        description: "Treat unapproved solver version as approved",
        location: "crates/probare-driver/src/manifest.rs:22",
        killer_suite: "tests:driver",
    },
    MutantInfo {
        id: "M61",
        component: "probare-driver",
        description: "Ignore solver non-zero crash exit code",
        location: "crates/probare-driver/src/driver.rs:85",
        killer_suite: "tests:driver",
    },
    MutantInfo {
        id: "M62",
        component: "probare-driver",
        description: "Return Sat on solver timeout",
        location: "crates/probare-driver/src/driver.rs:100",
        killer_suite: "tests:driver",
    },
    MutantInfo {
        id: "M63",
        component: "probare-cli",
        description: "Interpret negative signed model bit-vector as unsigned",
        location: "crates/probare-cli/src/pipeline.rs:300",
        killer_suite: "conformance:003",
    },
    MutantInfo {
        id: "M64",
        component: "probare-interp",
        description: "Wrap on addition overflow instead of returning Error(Overflow)",
        location: "crates/probare-interp/src/eval.rs:318",
        killer_suite: "conformance:112",
    },
    MutantInfo {
        id: "M65",
        component: "probare-interp",
        description: "Return zero on division by zero instead of Error(DivZero)",
        location: "crates/probare-interp/src/eval.rs:331",
        killer_suite: "conformance:110",
    },
    MutantInfo {
        id: "M66",
        component: "probare-interp",
        description: "Modulo indexing on array OOB instead of Error(OutOfBounds)",
        location: "crates/probare-interp/src/eval.rs:113",
        killer_suite: "conformance:111",
    },
    MutantInfo {
        id: "M67",
        component: "probare-interp",
        description: "Ignore assert statement failure in interpreter",
        location: "crates/probare-interp/src/exec.rs:381",
        killer_suite: "conformance:227",
    },
    MutantInfo {
        id: "M68",
        component: "probare-sema",
        description: "Allow duplicate function declarations",
        location: "crates/probare-sema/src/lib.rs:40",
        killer_suite: "tests:sema",
    },
    MutantInfo {
        id: "M69",
        component: "probare-sema",
        description: "Allow out-of-range integer literals",
        location: "crates/probare-sema/src/typecheck.rs:110",
        killer_suite: "tests:sema",
    },
    MutantInfo {
        id: "M71",
        component: "probare-interp",
        description: "Confirm violation on internal interpreter lookup failure",
        location: "crates/probare-interp/src/eval.rs:125",
        killer_suite: "tests:interp",
    },
    MutantInfo {
        id: "M72",
        component: "probare-vcgen",
        description: "Reuse the same result symbol name for every call site",
        location: "crates/probare-vcgen/src/generator.rs:175",
        killer_suite: "conformance:205",
    },
    MutantInfo {
        id: "M76",
        component: "probare-vcgen",
        description: "Assume callee precondition instead of proving it",
        location: "crates/probare-vcgen/src/generator.rs:293",
        killer_suite: "conformance:209",
    },
    MutantInfo {
        id: "M77",
        component: "probare-vcgen",
        description: "Drop call-argument safety obligations",
        location: "crates/probare-vcgen/src/generator.rs:328",
        killer_suite: "conformance:224",
    },
    MutantInfo {
        id: "M80",
        component: "probare-vcgen",
        description: "Add callee ensures assumption to only the first continuation",
        location: "crates/probare-vcgen/src/generator.rs:244",
        killer_suite: "conformance:206",
    },
    MutantInfo {
        id: "M110",
        component: "probare-llvm",
        description: "Drop the AddNsw definedness obligation for `add nsw`",
        location: "crates/probare-llvm/src/lower.rs:285",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M111",
        component: "probare-llvm",
        description: "Drop the DivZero definedness obligation for `sdiv`",
        location: "crates/probare-llvm/src/lower.rs:310",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M112",
        component: "probare-llvm",
        description: "Drop the ShiftRange definedness obligation for `shl`",
        location: "crates/probare-llvm/src/lower.rs:320",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M113",
        component: "probare-llvm",
        description: "Drop the NegMin definedness obligation for `sub nsw 0, x`",
        location: "crates/probare-llvm/src/lower.rs:293",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M114",
        component: "probare-llvm",
        description: "Drop the predecessor path condition from edge conditions",
        location: "crates/probare-llvm/src/lower.rs:688",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M115",
        component: "probare-llvm",
        description: "Drop the Unwind (unwinding assertion) obligation entirely",
        location: "crates/probare-llvm/src/lower.rs:756",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M116",
        component: "probare-llvm",
        description: "Weaken the Unwind goal to True (always proved)",
        location: "crates/probare-llvm/src/lower.rs:762",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M117",
        component: "probare-llvm",
        description: "Drop the bound_insufficient cap for unproved Unwind",
        location: "crates/probare-llvm/src/verify.rs:207",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M118",
        component: "probare-llvm",
        description: "Drop the Oob (bounds) obligation for loads and stores",
        location: "crates/probare-llvm/src/lower.rs:1220",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M119",
        component: "probare-llvm",
        description: "Drop the Uninit (uninitialized-read) obligation for loads",
        location: "crates/probare-llvm/src/lower.rs:1229",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M120",
        component: "probare-llvm",
        description: "Drop the OobGep (in-bounds) obligation for getelementptr",
        location: "crates/probare-llvm/src/lower.rs:1284",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M121",
        component: "probare-ir",
        description: "Drop UseAfterFree liveness safety check (return True)",
        location: "crates/probare-ir/src/predicates.rs:340",
        killer_suite: "tests:probare-ir",
    },
    MutantInfo {
        id: "M122",
        component: "probare-ir",
        description: "Weaken UseAfterFree refcount > 0 check to refcount >= 0",
        location: "crates/probare-ir/src/predicates.rs:346",
        killer_suite: "tests:probare-ir",
    },
    MutantInfo {
        id: "M123",
        component: "probare-ir",
        description: "Drop RefcountUnderflow safety check on decrement",
        location: "crates/probare-ir/src/predicates.rs:362",
        killer_suite: "tests:probare-ir",
    },
    MutantInfo {
        id: "M124",
        component: "probare-llvm",
        description: "Drop UseAfterFree obligation at pointer dereference",
        location: "crates/probare-llvm/src/lower.rs:1900",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M125",
        component: "probare-llvm",
        description: "Drop RefcountUnderflow obligation on refcount decrement",
        location: "crates/probare-llvm/src/refcount.rs:240",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M126",
        component: "probare-ir",
        description: "Drop DataRace safety predicate check (return True)",
        location: "crates/probare-ir/src/predicates.rs:380",
        killer_suite: "tests:probare-ir",
    },
    MutantInfo {
        id: "M127",
        component: "probare-ir",
        description: "Weaken DataRace byte-range overlap check to False",
        location: "crates/probare-ir/src/predicates.rs:390",
        killer_suite: "tests:probare-ir",
    },
    MutantInfo {
        id: "M128",
        component: "probare-llvm",
        description: "Drop DataRace obligation emission across concurrent interleavings",
        location: "crates/probare-llvm/src/concurrency.rs:420",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M129",
        component: "probare-llvm",
        description: "Ignore common held mutex lock in happens-before synchronization",
        location: "crates/probare-llvm/src/concurrency.rs:395",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M130",
        component: "probare-ir",
        description: "Drop HeapCorruption freelist metadata safety check (return True)",
        location: "crates/probare-ir/src/allocator_model.rs:83",
        killer_suite: "tests:probare-ir",
    },
    MutantInfo {
        id: "M131",
        component: "probare-ir",
        description: "Shrink free-chunk metadata protection window from 16 bytes (fd+bk) to 8 bytes (fd only)",
        location: "crates/probare-ir/src/allocator_model.rs:86",
        killer_suite: "tests:probare-ir",
    },
    MutantInfo {
        id: "M132",
        component: "probare-llvm",
        description: "Drop HeapCorruption obligation emission on heap chunk writes",
        location: "crates/probare-llvm/src/heap_model.rs:58",
        killer_suite: "tests:probare-llvm",
    },
    MutantInfo {
        id: "M133",
        component: "probare-llvm",
        description: "Fail to transition freed chunk is_free flag to 1 in AllocatorState",
        location: "crates/probare-llvm/src/heap_model.rs:45",
        killer_suite: "tests:probare-llvm",
    },
];

/// Unified iterator over every registered mutant across both lanes' slices.
/// Consumers that must not miss a mutant (the mutation harness, the
/// anti-dead-entry mechanism test) should iterate with this, not `MUTANTS`.
pub fn all_mutants() -> impl Iterator<Item = &'static MutantInfo> {
    MUTANTS.iter().chain(crate::mutation_g::MUTANTS_G.iter())
}
