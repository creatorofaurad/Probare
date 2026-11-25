//! Instruction selection: lower every MIR operation to x86-64/ISA mnemonics + peephole.

use crate::mir::*;

/// A selected machine instruction prior to register allocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineInst {
    pub mnemonic: String,
    pub operands: Vec<String>,
    pub dest: Option<String>,
}

/// A selected function.
#[derive(Debug, Clone)]
pub struct SelectedFn {
    pub name: String,
    pub blocks: Vec<Vec<MachineInst>>,
}

/// Module-level instruction selection output.
#[derive(Debug, Clone, Default)]
pub struct Selected {
    pub functions: Vec<SelectedFn>,
}

/// Select target machine instructions for all functions in `m`.
pub fn select(m: &Mir) -> Selected {
    let mut out = Selected::default();
    for f in &m.functions {
        let mut blocks = Vec::with_capacity(f.blocks.len());
        for b in &f.blocks {
            let mut insts = Vec::with_capacity(b.insts.len() + 2);
            for i in &b.insts {
                let (mn, ops, has_dest) = match &i.op {
                    Op::Add(a, b) => ("ADD", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::Sub(a, b) => ("SUB", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::Mul(a, b) => ("IMUL", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::Div(a, b) => ("DIV", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::Rem(a, b) => ("DIV", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::And(a, b) => ("AND", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::Or(a, b) => ("OR", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::Xor(a, b) => ("XOR", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::Shl(a, b) => ("SHL", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::Shr(a, b) => ("SHR", vec![format!("v{}", a.0), format!("v{}", b.0)], true),
                    Op::Cmp { a, b, .. } => {
                        ("CMP", vec![format!("v{}", a.0), format!("v{}", b.0)], true)
                    }
                    Op::Select { c, t, f } => (
                        "CMOVE",
                        vec![format!("v{}", c.0), format!("v{}", t.0), format!("v{}", f.0)],
                        true,
                    ),
                    Op::Load { addr } => ("MOV", vec![format!("[v{}]", addr.0)], true),
                    Op::Store { addr, val } => (
                        "MOV",
                        vec![format!("[v{}]", addr.0), format!("v{}", val.0)],
                        false,
                    ),
                    Op::Const { value } => ("MOV", vec![format!("{value}")], true),
                    Op::Copy(v) => ("MOV", vec![format!("v{}", v.0)], true),
                    Op::GEP { base, offset } => (
                        "LEA",
                        vec![format!("v{}", base.0), format!("v{}", offset.0)],
                        true,
                    ),
                    Op::Cast { val, .. } => ("MOVSXD", vec![format!("v{}", val.0)], true),
                    Op::Alloc { size } => ("SUB", vec!["rsp".into(), format!("{size}")], true),
                    Op::Free { ptr } => ("CALL", vec![format!("v{}", ptr.0), "free".into()], false),
                    Op::Phi(vs) => (
                        "MOV",
                        vs.iter().map(|(_, v)| format!("v{}", v.0)).collect(),
                        true,
                    ),
                    Op::VectorOp { lanes, .. } => (
                        "VPADDD",
                        lanes.iter().map(|l| format!("v{}", l.0)).collect(),
                        true,
                    ),
                    Op::Call { name, args } => (
                        "CALL",
                        args.iter()
                            .map(|a| format!("v{}", a.0))
                            .chain(std::iter::once(name.clone()))
                            .collect(),
                        true,
                    ),
                };
                insts.push(MachineInst {
                    mnemonic: mn.into(),
                    operands: ops,
                    dest: if has_dest {
                        Some(format!("v{}", i.dest.0))
                    } else {
                        None
                    },
                });
            }
            match &b.term {
                Term::Ret(Some(v)) => {
                    insts.push(MachineInst {
                        mnemonic: "MOV".into(),
                        operands: vec![format!("v{}", v.0)],
                        dest: Some("r0".into()),
                    });
                    insts.push(MachineInst {
                        mnemonic: "RET".into(),
                        operands: vec![],
                        dest: None,
                    });
                }
                Term::Ret(None) => {
                    insts.push(MachineInst {
                        mnemonic: "RET".into(),
                        operands: vec![],
                        dest: None,
                    });
                }
                Term::Br(target) => {
                    insts.push(MachineInst {
                        mnemonic: "JMP".into(),
                        operands: vec![format!("bb{}", target.0)],
                        dest: None,
                    });
                }
                Term::CondBr { cond, t, f } => {
                    insts.push(MachineInst {
                        mnemonic: "CMP".into(),
                        operands: vec![format!("v{}", cond.0), "0".into()],
                        dest: None,
                    });
                    insts.push(MachineInst {
                        mnemonic: "JNE".into(),
                        operands: vec![format!("bb{}", t.0)],
                        dest: None,
                    });
                    insts.push(MachineInst {
                        mnemonic: "JMP".into(),
                        operands: vec![format!("bb{}", f.0)],
                        dest: None,
                    });
                }
                Term::Unreachable => {
                    insts.push(MachineInst {
                        mnemonic: "UD2".into(),
                        operands: vec![],
                        dest: None,
                    });
                }
            }
            insts = peephole(insts);
            blocks.push(insts);
        }
        out.functions.push(SelectedFn {
            name: f.name.clone(),
            blocks,
        });
    }
    out
}

/// Peephole pass: eliminate `MOV r, r`, simplify `ADD r, 0 -> MOV`, `XOR r, r` canonicalization.
fn peephole(mut insts: Vec<MachineInst>) -> Vec<MachineInst> {
    insts.retain(|i| {
        !(i.mnemonic == "MOV"
            && i.operands.len() == 1
            && i.dest.as_deref() == Some(i.operands[0].as_str()))
    });
    for i in &mut insts {
        if i.mnemonic == "ADD" && i.operands.get(1).map(|s| s == "0").unwrap_or(false) {
            i.mnemonic = "MOV".into();
            i.operands.truncate(1);
        }
    }
    insts
}
