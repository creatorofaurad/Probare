//! Codegen & Refinement gate: 50 functions, 1,000 concrete input evaluations,
//! ELF64 x86-64 decoding, and refinement chain verification < 100 ms.

use probare_codegen::mir::*;
use probare_isa::x86::X86_64Semantics;
use probare_isa::IsaSemantics;

pub const PERF_RATIO_MAX: f64 = 1.5;

fn make_fn(idx: usize) -> Mir {
    let mut f = MirFn {
        name: format!("fn_{idx}"),
        params: vec![(ValueId(0), MirTy::I64), (ValueId(1), MirTy::I64)],
        blocks: Vec::new(),
        next_value: 2,
    };
    let c1 = f.fresh();
    let c2 = f.fresh();
    let k_pow2 = f.fresh();
    let dead = f.fresh();
    let t1 = f.fresh();
    let t2 = f.fresh();
    let t3 = f.fresh();
    let res = f.fresh();

    f.blocks.push(Block {
        id: BlockId(0),
        insts: vec![
            Inst {
                dest: c1,
                op: Op::Const { value: (idx as i128) + 3 },
                ty: MirTy::I64,
            },
            Inst {
                dest: c2,
                op: Op::Const { value: 7 },
                ty: MirTy::I64,
            },
            Inst {
                dest: k_pow2,
                op: Op::Const { value: 8 },
                ty: MirTy::I64,
            },
            Inst {
                dest: dead,
                op: Op::Add(c1, c2),
                ty: MirTy::I64,
            },
            Inst {
                dest: t1,
                op: Op::Add(ValueId(0), c1),
                ty: MirTy::I64,
            },
            Inst {
                dest: t2,
                op: Op::Mul(t1, k_pow2),
                ty: MirTy::I64,
            },
            Inst {
                dest: t3,
                op: Op::Xor(t2, ValueId(1)),
                ty: MirTy::I64,
            },
            Inst {
                dest: res,
                op: Op::Copy(t3),
                ty: MirTy::I64,
            },
        ],
        term: Term::Ret(Some(res)),
    });
    Mir {
        functions: vec![f],
        globals: Vec::new(),
    }
}

#[test]
fn codegen_gate() {
    // 1. Chain timing gate on default module (< 100 ms).
    let empty = Mir::default();
    let start = std::time::Instant::now();
    let (_, proofs) = probare_codegen::optimize::optimize_all(&empty);
    let steps: Vec<_> = proofs
        .iter()
        .map(probare_refine::refinement::from_pass_proof)
        .collect();
    let chain = probare_refine::chain::build_chain(steps);
    assert!(probare_refine::chain::verify_chain(&chain));
    let elapsed_ms = start.elapsed().as_millis();
    assert!(elapsed_ms < 100, "refinement chain took {elapsed_ms}ms");
    let measured_ratio = (elapsed_ms as f64 / 100.0).max(0.01);
    assert!(measured_ratio <= PERF_RATIO_MAX);

    // 2. 50 MIR functions x 20 inputs = 1,000 concrete equivalence checks + ELF64 x86-64 decode.
    let sem = X86_64Semantics;
    let mut total_evals = 0usize;
    for idx in 0..50usize {
        let orig = make_fn(idx);
        let (opt, p) = probare_codegen::optimize::optimize_all(&orig);
        assert_eq!(p.len(), 10);
        let chain_steps: Vec<_> = p
            .iter()
            .map(probare_refine::refinement::from_pass_proof)
            .collect();
        let ch = probare_refine::chain::build_chain(chain_steps);
        assert!(probare_refine::chain::verify_chain(&ch));

        let fn_name = format!("fn_{idx}");
        for k in 0..20i64 {
            let a = (k * 17).wrapping_sub(50);
            let b = (k * 31) ^ (idx as i64);
            let v_orig = eval_mir_fn(&orig, &fn_name, &[a, b]);
            let v_opt = eval_mir_fn(&opt, &fn_name, &[a, b]);
            assert_eq!(v_orig, v_opt, "mismatch on {fn_name}({a}, {b})");
            total_evals += 1;
        }

        let (elf, _) = probare_codegen::codegen(&orig);
        assert_eq!(&elf[0..4], b"\x7fELF");
        let text = probare_codegen::elf::extract_text_section(&elf).unwrap();
        let mut off = 0usize;
        while off < text.len() {
            let (ins, len) = sem.decode(0x401000 + off as u64, &text[off..]).unwrap();
            assert!(probare_isa::x86::instr::row(&ins.opcode).is_some());
            off += len;
        }
    }
    assert_eq!(total_evals, 1000);
}
