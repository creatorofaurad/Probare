//! Codegen acceptance gate + unit tests for MIR, all 10 passes, isel, regalloc, schedule, ELF64.

use crate::mir::*;
use crate::optimize::*;
use probare_isa::x86::X86_64Semantics;
use probare_isa::IsaSemantics;

fn sample() -> Mir {
    let mut f = MirFn {
        name: "f".into(),
        params: vec![(ValueId(0), MirTy::I64), (ValueId(1), MirTy::I64)],
        blocks: vec![],
        next_value: 2,
    };
    let v2 = f.fresh();
    let v3 = f.fresh();
    let v4 = f.fresh();
    f.blocks.push(Block {
        id: BlockId(0),
        insts: vec![
            Inst {
                dest: v2,
                op: Op::Const { value: 2 },
                ty: MirTy::I64,
            },
            Inst {
                dest: v3,
                op: Op::Const { value: 3 },
                ty: MirTy::I64,
            },
            Inst {
                dest: v4,
                op: Op::Add(v2, v3),
                ty: MirTy::I64,
            },
        ],
        term: Term::Ret(Some(v4)),
    });
    Mir {
        functions: vec![f],
        globals: vec![],
    }
}

#[test]
fn const_prop_folds() {
    let (m, _) = const_prop(&sample());
    assert!(matches!(
        m.functions[0].blocks[0].insts[2].op,
        Op::Const { value: 5 }
    ));
}

#[test]
fn dce_removes_unused() {
    let mut m = sample();
    let v = m.functions[0].fresh();
    m.functions[0].blocks[0].insts.push(Inst {
        dest: v,
        op: Op::Const { value: 99 },
        ty: MirTy::I64,
    });
    let (o, _) = dce(&m);
    assert!(o.functions[0].blocks[0].insts.len() < m.functions[0].blocks[0].insts.len());
}

#[test]
fn strength_reduce_materializes_shift_const() {
    let mut f = MirFn {
        name: "mul8".into(),
        params: vec![(ValueId(0), MirTy::I64)],
        blocks: vec![],
        next_value: 1,
    };
    let c8 = f.fresh();
    let res = f.fresh();
    f.blocks.push(Block {
        id: BlockId(0),
        insts: vec![
            Inst {
                dest: c8,
                op: Op::Const { value: 8 },
                ty: MirTy::I64,
            },
            Inst {
                dest: res,
                op: Op::Mul(ValueId(0), c8),
                ty: MirTy::I64,
            },
        ],
        term: Term::Ret(Some(res)),
    });
    let orig = Mir {
        functions: vec![f],
        globals: vec![],
    };
    let (reduced, _) = strength_reduce(&orig);
    assert!(reduced.functions[0].blocks[0]
        .insts
        .iter()
        .any(|i| matches!(i.op, Op::Shl(_, _))));
    for x in [-10i64, 0, 1, 7, 42, 1024] {
        assert_eq!(
            eval_mir_fn(&orig, "mul8", &[x]),
            eval_mir_fn(&reduced, "mul8", &[x])
        );
    }
}

#[test]
fn inline_splices_small_callee() {
    let helper = MirFn {
        name: "inc".into(),
        params: vec![(ValueId(0), MirTy::I64)],
        blocks: vec![Block {
            id: BlockId(0),
            insts: vec![
                Inst {
                    dest: ValueId(1),
                    op: Op::Const { value: 1 },
                    ty: MirTy::I64,
                },
                Inst {
                    dest: ValueId(2),
                    op: Op::Add(ValueId(0), ValueId(1)),
                    ty: MirTy::I64,
                },
            ],
            term: Term::Ret(Some(ValueId(2))),
        }],
        next_value: 3,
    };
    let caller = MirFn {
        name: "main_fn".into(),
        params: vec![(ValueId(0), MirTy::I64)],
        blocks: vec![Block {
            id: BlockId(0),
            insts: vec![Inst {
                dest: ValueId(1),
                op: Op::Call {
                    name: "inc".into(),
                    args: vec![ValueId(0)],
                },
                ty: MirTy::I64,
            }],
            term: Term::Ret(Some(ValueId(1))),
        }],
        next_value: 2,
    };
    let m = Mir {
        functions: vec![helper, caller],
        globals: vec![],
    };
    let (inlined, _) = inline(&m);
    assert!(!inlined.functions[1].blocks[0]
        .insts
        .iter()
        .any(|i| matches!(i.op, Op::Call { .. })));
    assert_eq!(
        eval_mir_fn(&m, "main_fn", &[41]),
        eval_mir_fn(&inlined, "main_fn", &[41])
    );
    assert_eq!(eval_mir_fn(&inlined, "main_fn", &[41]), Some(42));
}

#[test]
fn regalloc_colors_and_spills() {
    let mut f = MirFn {
        name: "pressure".into(),
        params: vec![(ValueId(0), MirTy::I64)],
        blocks: vec![],
        next_value: 1,
    };
    let mut insts = Vec::new();
    let mut live_ids = Vec::new();
    for k in 0..18 {
        let id = f.fresh();
        insts.push(Inst {
            dest: id,
            op: Op::Const { value: k },
            ty: MirTy::I64,
        });
        live_ids.push(id);
    }
    let mut acc = live_ids[0];
    for &id in &live_ids[1..] {
        let next = f.fresh();
        insts.push(Inst {
            dest: next,
            op: Op::Add(acc, id),
            ty: MirTy::I64,
        });
        acc = next;
    }
    f.blocks.push(Block {
        id: BlockId(0),
        insts,
        term: Term::Ret(Some(acc)),
    });
    let m = Mir {
        functions: vec![f],
        globals: vec![],
    };
    let sel = crate::isel::select(&m);
    let alloc = crate::regalloc::allocate(&sel);
    assert!(
        !alloc.functions[0].spills.is_empty(),
        ">14 simultaneously live vregs must spill"
    );
}

#[test]
fn optimize_all_produces_10_proofs() {
    let (_, p) = optimize_all(&sample());
    assert_eq!(p.len(), 10);
    for proof in &p {
        assert!(proof.query.contains("(set-logic QF_ABV)"));
        assert!(proof.query.contains("(check-sat)"));
    }
}

#[test]
fn elf_magic_and_x86_decode() {
    let (bytes, _) = crate::codegen(&sample());
    assert_eq!(&bytes[0..4], &[0x7f, b'E', b'L', b'F']);
    assert_eq!(bytes[4], 2);
    assert_eq!(u16::from_le_bytes([bytes[18], bytes[19]]), 62);
    let text = crate::elf::extract_text_section(&bytes).expect("valid .text");
    let sem = X86_64Semantics;
    let mut pc = 0x401000u64;
    let mut off = 0usize;
    let mut decoded = 0usize;
    while off < text.len() {
        let (ins, len) = sem.decode(pc, &text[off..]).expect("valid x86 encoding");
        assert!(probare_isa::x86::instr::row(&ins.opcode).is_some());
        off += len;
        pc += len as u64;
        decoded += 1;
    }
    assert!(decoded > 0);
}

#[test]
fn smt_encoding() {
    let s = crate::mir::encode_smt(&sample().functions[0]);
    assert!(s.contains("bvadd"));
}

#[test]
fn acceptance_gate() {
    let orig = sample();
    let (opt, p) = optimize_all(&orig);
    assert_eq!(p.len(), 10);
    assert_eq!(
        eval_mir_fn(&orig, "f", &[10, 20]),
        eval_mir_fn(&opt, "f", &[10, 20])
    );
    assert_eq!(eval_mir_fn(&opt, "f", &[10, 20]), Some(5));
}
