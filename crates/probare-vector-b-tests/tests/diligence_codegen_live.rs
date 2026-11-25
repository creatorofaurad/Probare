//! Diligence Gate 2/5: Live Z3 + Bitwuzla bit-exact SSA translation validation
//! across all 10 optimization passes, negative counterexample soundness test,
//! and native System V AMD64 x86-64 execution parity + timing vs `gcc -O2`.

use std::io::Write;
use std::process::{Command, Stdio};

use probare_codegen::elf::emit_sysv_x86_64_asm;
use probare_codegen::mir::{eval_mir_fn, Block, BlockId, Inst, Mir, MirFn, MirTy, Op, Term, ValueId};
use probare_codegen::optimize::{optimize_all, refinement_query};

fn find_bin(candidates: &[&str]) -> String {
    for &c in candidates {
        if std::path::Path::new(c).is_file() {
            return c.to_string();
        }
    }
    candidates[candidates.len() - 1].to_string()
}

fn run_smt_solver(bin: &str, args: &[&str], query: &str) -> String {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to spawn solver {bin}: {e}"));
    {
        let stdin = child.stdin.as_mut().expect("solver stdin");
        stdin
            .write_all(query.as_bytes())
            .expect("write query to solver stdin");
    }
    let out = child.wait_with_output().expect("wait for solver");
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(
        out.status.success(),
        "solver {bin} exited {:?}\nstderr: {stderr}\nstdout: {stdout}\nquery:\n{query}",
        out.status
    );
    stdout
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

fn build_rich_pipeline_mir() -> Mir {
    // Small pure helper to exercise `inline`: helper(x) = (x ^ 0x55) + 7
    let helper = MirFn {
        name: "helper_mix".into(),
        params: vec![(ValueId(0), MirTy::I64)],
        blocks: vec![Block {
            id: BlockId(0),
            insts: vec![
                Inst { dest: ValueId(1), op: Op::Const { value: 0x55 }, ty: MirTy::I64 },
                Inst { dest: ValueId(2), op: Op::Xor(ValueId(0), ValueId(1)), ty: MirTy::I64 },
                Inst { dest: ValueId(3), op: Op::Const { value: 7 }, ty: MirTy::I64 },
                Inst { dest: ValueId(4), op: Op::Add(ValueId(2), ValueId(3)), ty: MirTy::I64 },
            ],
            term: Term::Ret(Some(ValueId(4))),
        }],
        next_value: 5,
    };

    // Main function exercising const_prop, dce, cse, strength_reduce, copy_prop, inline, dse, gvn.
    let main_fn = MirFn {
        name: "verify_pipeline".into(),
        params: vec![
            (ValueId(0), MirTy::I64), // x
            (ValueId(1), MirTy::I64), // y
            (ValueId(2), MirTy::Ptr), // addr
        ],
        blocks: vec![Block {
            id: BlockId(0),
            insts: vec![
                // Constant folding (const_prop)
                Inst { dest: ValueId(3), op: Op::Const { value: 10 }, ty: MirTy::I64 },
                Inst { dest: ValueId(4), op: Op::Const { value: 22 }, ty: MirTy::I64 },
                Inst { dest: ValueId(5), op: Op::Add(ValueId(3), ValueId(4)), ty: MirTy::I64 }, // 32
                // Dead computation (dce)
                Inst { dest: ValueId(6), op: Op::Mul(ValueId(0), ValueId(1)), ty: MirTy::I64 },
                // CSE + GVN (commutative x + y and y + x)
                Inst { dest: ValueId(7), op: Op::Add(ValueId(0), ValueId(1)), ty: MirTy::I64 },
                Inst { dest: ValueId(8), op: Op::Add(ValueId(0), ValueId(1)), ty: MirTy::I64 },
                Inst { dest: ValueId(9), op: Op::Add(ValueId(1), ValueId(0)), ty: MirTy::I64 },
                // Strength reduction: * 8, / 16, % 32
                Inst { dest: ValueId(10), op: Op::Const { value: 8 }, ty: MirTy::I64 },
                Inst { dest: ValueId(11), op: Op::Mul(ValueId(7), ValueId(10)), ty: MirTy::I64 },
                Inst { dest: ValueId(12), op: Op::Const { value: 16 }, ty: MirTy::I64 },
                Inst { dest: ValueId(13), op: Op::Div(ValueId(8), ValueId(12)), ty: MirTy::I64 },
                Inst { dest: ValueId(14), op: Op::Rem(ValueId(9), ValueId(5)), ty: MirTy::I64 },
                // Copy chain (copy_prop)
                Inst { dest: ValueId(15), op: Op::Copy(ValueId(11)), ty: MirTy::I64 },
                // Inlining target (inline)
                Inst {
                    dest: ValueId(16),
                    op: Op::Call { name: "helper_mix".into(), args: vec![ValueId(15)] },
                    ty: MirTy::I64,
                },
                // Dead store followed by overwriting store + load (dse)
                Inst { dest: ValueId(17), op: Op::Store { addr: ValueId(2), val: ValueId(13) }, ty: MirTy::I64 },
                Inst { dest: ValueId(18), op: Op::Store { addr: ValueId(2), val: ValueId(16) }, ty: MirTy::I64 },
                Inst { dest: ValueId(19), op: Op::Load { addr: ValueId(2) }, ty: MirTy::I64 },
                // Combine live results
                Inst { dest: ValueId(20), op: Op::Add(ValueId(19), ValueId(13)), ty: MirTy::I64 },
                Inst { dest: ValueId(21), op: Op::Xor(ValueId(20), ValueId(14)), ty: MirTy::I64 },
            ],
            term: Term::Ret(Some(ValueId(21))),
        }],
        next_value: 22,
    };

    Mir {
        functions: vec![helper, main_fn],
        globals: vec![],
    }
}

#[test]
fn codegen_10_passes_bit_exact_dual_solver_z3_and_bitwuzla() {
    let z3 = find_bin(&["/home/charles/.local/bin/z3", "/usr/bin/z3", "z3"]);
    let bitwuzla = find_bin(&["/usr/local/bin/bitwuzla", "/usr/bin/bitwuzla", "bitwuzla"]);

    let orig = build_rich_pipeline_mir();
    let (opt, proofs) = optimize_all(&orig);
    assert_eq!(proofs.len(), 10);

    // Confirm real transformations happened (not a no-op pipeline).
    let orig_insts = orig.functions[1].blocks[0].insts.len();
    let opt_insts = opt.functions[1].blocks[0].insts.len();
    assert!(
        !opt.functions[1].blocks[0]
            .insts
            .iter()
            .any(|i| matches!(i.op, Op::Call { .. })),
        "inline pass should have spliced helper_mix"
    );
    let opt_stores = opt.functions[1].blocks[0]
        .insts
        .iter()
        .filter(|i| matches!(i.op, Op::Store { .. }))
        .count();
    assert_eq!(opt_stores, 1, "DSE should eliminate the dead overwritten store");

    // Prove EVERY SINGLE ONE of the 10 pass refinement queries bit-exact UNSAT on BOTH Z3 and Bitwuzla!
    for p in &proofs {
        assert!(
            !p.query.contains("visible_"),
            "pass {} fell back to uninterpreted placeholder instead of bit-exact QF_ABV:\n{}",
            p.pass,
            p.query
        );
        assert!(
            p.query.contains("(distinct "),
            "pass {} query missing negation of bit-exact equivalence",
            p.pass
        );
        let z3_ans = run_smt_solver(&z3, &["-in"], &p.query);
        let bw_ans = run_smt_solver(&bitwuzla, &[], &p.query);
        assert_eq!(
            z3_ans, "unsat",
            "Z3 failed to prove pass {} equivalent:\n{}",
            p.pass, p.query
        );
        assert_eq!(
            bw_ans, "unsat",
            "Bitwuzla failed to prove pass {} equivalent:\n{}",
            p.pass, p.query
        );
    }

    eprintln!(
        "[DILIGENCE 2/5] 10/10 optimization passes bit-exact UNSAT on BOTH live Z3 and live Bitwuzla (orig_insts={orig_insts} -> opt_insts={opt_insts})"
    );
}

#[test]
fn codegen_translation_validation_catches_injected_compiler_bug() {
    let z3 = find_bin(&["/home/charles/.local/bin/z3", "/usr/bin/z3", "z3"]);
    let bitwuzla = find_bin(&["/usr/local/bin/bitwuzla", "/usr/bin/bitwuzla", "bitwuzla"]);

    let orig = build_rich_pipeline_mir();
    let (mut sabotaged, _) = optimize_all(&orig);

    // Inject a subtle miscompilation bug: flip the final Xor into an Or.
    let last_inst = sabotaged.functions[1].blocks[0]
        .insts
        .last_mut()
        .expect("last inst");
    if let Op::Xor(a, b) = last_inst.op {
        last_inst.op = Op::Or(a, b);
    } else {
        panic!("expected final Xor instruction to sabotage");
    }

    let query = refinement_query(
        "sabotaged_opt",
        "verify_pipeline",
        &orig.functions[1],
        &sabotaged.functions[1],
        &orig.functions,
        &sabotaged.functions,
    );
    let z3_ans = run_smt_solver(&z3, &["-in"], &query);
    let bw_ans = run_smt_solver(&bitwuzla, &[], &query);
    assert_eq!(z3_ans, "sat", "Z3 MUST catch the injected compiler bug as SAT");
    assert_eq!(bw_ans, "sat", "Bitwuzla MUST catch the injected compiler bug as SAT");
    eprintln!(
        "[DILIGENCE 2/5] Negative soundness check PASSED: injected 1-op bug caught as SAT by BOTH live Z3 and live Bitwuzla"
    );
}

#[test]
fn codegen_native_x86_64_execution_parity_and_timing_vs_gcc_o2() {
    let z3 = find_bin(&["/home/charles/.local/bin/z3", "/usr/bin/z3", "z3"]);
    let bitwuzla = find_bin(&["/usr/local/bin/bitwuzla", "/usr/bin/bitwuzla", "bitwuzla"]);

    // Pure 4-arg 64-bit kernel hash function:
    //   (((a * 8) ^ (b / 16)) + (c % 32) + ((d + a) * 3)) ^ (a + d)
    // Exercises strength_reduce (*8, /16, %32), gvn (d+a vs a+d), cse, copy_prop, dce.
    let f = MirFn {
        name: "probare_kernel_hash".into(),
        params: vec![
            (ValueId(0), MirTy::I64), // a
            (ValueId(1), MirTy::I64), // b
            (ValueId(2), MirTy::I64), // c
            (ValueId(3), MirTy::I64), // d
        ],
        blocks: vec![Block {
            id: BlockId(0),
            insts: vec![
                Inst { dest: ValueId(4), op: Op::Const { value: 8 }, ty: MirTy::I64 },
                Inst { dest: ValueId(5), op: Op::Mul(ValueId(0), ValueId(4)), ty: MirTy::I64 },
                Inst { dest: ValueId(6), op: Op::Const { value: 16 }, ty: MirTy::I64 },
                Inst { dest: ValueId(7), op: Op::Div(ValueId(1), ValueId(6)), ty: MirTy::I64 },
                Inst { dest: ValueId(8), op: Op::Xor(ValueId(5), ValueId(7)), ty: MirTy::I64 },
                Inst { dest: ValueId(9), op: Op::Const { value: 32 }, ty: MirTy::I64 },
                Inst { dest: ValueId(10), op: Op::Rem(ValueId(2), ValueId(9)), ty: MirTy::I64 },
                Inst { dest: ValueId(11), op: Op::Add(ValueId(8), ValueId(10)), ty: MirTy::I64 },
                Inst { dest: ValueId(12), op: Op::Add(ValueId(3), ValueId(0)), ty: MirTy::I64 },
                Inst { dest: ValueId(13), op: Op::Const { value: 3 }, ty: MirTy::I64 },
                Inst { dest: ValueId(14), op: Op::Mul(ValueId(12), ValueId(13)), ty: MirTy::I64 },
                Inst { dest: ValueId(15), op: Op::Add(ValueId(11), ValueId(14)), ty: MirTy::I64 },
                Inst { dest: ValueId(16), op: Op::Add(ValueId(0), ValueId(3)), ty: MirTy::I64 },
                Inst { dest: ValueId(17), op: Op::Xor(ValueId(15), ValueId(16)), ty: MirTy::I64 },
            ],
            term: Term::Ret(Some(ValueId(17))),
        }],
        next_value: 18,
    };

    let mir = Mir { functions: vec![f], globals: vec![] };
    let (opt, proofs) = optimize_all(&mir);
    for p in &proofs {
        assert_eq!(run_smt_solver(&z3, &["-in"], &p.query), "unsat");
        assert_eq!(run_smt_solver(&bitwuzla, &[], &p.query), "unsat");
    }

    let asm = emit_sysv_x86_64_asm(&opt.functions[0]).expect("emit SysV AMD64 asm");
    assert!(
        asm.contains("shlq") && asm.contains("shrq") && !asm.contains("divq"),
        "expected strength-reduced shifts instead of divq in emitted x86-64 asm:\n{asm}"
    );

    let tmp_dir = std::env::temp_dir().join(format!("probare_diligence_codegen_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let asm_path = tmp_dir.join("probare_fn.s");
    let c_path = tmp_dir.join("driver.c");
    let bin_path = tmp_dir.join("parity_bench");

    std::fs::write(&asm_path, &asm).expect("write asm");
    let driver_c = r#"
#include <stdint.h>
#include <stdio.h>
#include <time.h>

extern uint64_t probare_kernel_hash(uint64_t a, uint64_t b, uint64_t c, uint64_t d);

__attribute__((noinline))
static uint64_t gcc_ref_kernel_hash(uint64_t a, uint64_t b, uint64_t c, uint64_t d) {
    uint64_t t1 = (a * 8ULL) ^ (b / 16ULL);
    uint64_t t2 = t1 + (c % 32ULL) + ((d + a) * 3ULL);
    return t2 ^ (a + d);
}

static uint64_t xorshift64(uint64_t *s) {
    uint64_t x = *s;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *s = x;
    return x;
}

static uint64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ULL + (uint64_t)ts.tv_nsec;
}

int main(void) {
    uint64_t edges[6] = {
        0ULL, 1ULL, 0x7fffffffffffffffULL, 0x8000000000000000ULL,
        0xffffffffffffffffULL, 0xdeadbeefcafebabeULL
    };
    uint64_t state = 0x9e3779b97f4a7c15ULL;
    for (int i = 0; i < 1000; i++) {
        uint64_t a = (i < 6) ? edges[i] : xorshift64(&state);
        uint64_t b = (i < 6) ? edges[(i + 1) % 6] : xorshift64(&state);
        uint64_t c = (i < 6) ? edges[(i + 2) % 6] : xorshift64(&state);
        uint64_t d = (i < 6) ? edges[(i + 3) % 6] : xorshift64(&state);
        uint64_t got = probare_kernel_hash(a, b, c, d);
        uint64_t exp = gcc_ref_kernel_hash(a, b, c, d);
        if (got != exp) {
            fprintf(stderr, "MISMATCH at i=%d: got=%llu exp=%llu\n",
                    i, (unsigned long long)got, (unsigned long long)exp);
            return 1;
        }
    }

    volatile uint64_t sink1 = 0, sink2 = 0;
    uint64_t t0 = now_ns();
    for (uint64_t i = 0; i < 1000000ULL; i++) {
        sink1 ^= probare_kernel_hash(i, i * 3ULL + 7ULL, i + 11ULL, i ^ 0x55AAULL);
    }
    uint64_t t1 = now_ns();
    for (uint64_t i = 0; i < 1000000ULL; i++) {
        sink2 ^= gcc_ref_kernel_hash(i, i * 3ULL + 7ULL, i + 11ULL, i ^ 0x55AAULL);
    }
    uint64_t t2 = now_ns();
    if (sink1 != sink2) {
        fprintf(stderr, "BENCH SINK MISMATCH\n");
        return 2;
    }
    printf("PARITY=1000/1000 PROBARE_NS=%llu GCC_O2_NS=%llu SINK=%016llx\n",
           (unsigned long long)(t1 - t0),
           (unsigned long long)(t2 - t1),
           (unsigned long long)sink1);
    return 0;
}
"#;
    std::fs::write(&c_path, driver_c).expect("write C driver");

    let cc = Command::new("/usr/bin/gcc")
        .args([
            "-O2",
            c_path.to_str().unwrap(),
            asm_path.to_str().unwrap(),
            "-o",
            bin_path.to_str().unwrap(),
        ])
        .output()
        .expect("invoke gcc");
    assert!(
        cc.status.success(),
        "gcc link failed:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );

    let run = Command::new(&bin_path).output().expect("execute native parity binary");
    let stdout = String::from_utf8_lossy(&run.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&run.stderr).trim().to_string();
    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert!(run.status.success(), "native binary failed: {stderr}\n{stdout}");
    assert!(stdout.contains("PARITY=1000/1000"), "unexpected output: {stdout}");

    // Also spot-check against MIR interpreter on edge case.
    let mir_val = eval_mir_fn(&opt, "probare_kernel_hash", &[12345, 67890, 999, -42]).unwrap() as u64;
    let rust_ref = (((12345u64.wrapping_mul(8)) ^ (67890u64 / 16))
        .wrapping_add(999u64 % 32)
        .wrapping_add(((-42i64 as u64).wrapping_add(12345)).wrapping_mul(3)))
        ^ (12345u64.wrapping_add(-42i64 as u64));
    assert_eq!(mir_val, rust_ref);

    eprintln!("[DILIGENCE 2/5] Native x86-64 execution parity vs gcc -O2: {stdout}");
}
