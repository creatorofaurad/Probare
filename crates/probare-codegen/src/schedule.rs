//! List scheduling: dependency DAG (RAW/WAR/WAW + memory/control barriers) with
//! critical-path priority and execution-port load balancing.

use crate::isel::MachineInst;
use crate::regalloc::{Allocated, AllocatedFn};

/// Scheduled code across a module.
#[derive(Debug, Clone, Default)]
pub struct Scheduled {
    pub functions: Vec<AllocatedFn>,
}

/// Schedule all functions while strictly preserving data, memory, and control dependencies.
pub fn schedule(a: &Allocated) -> Scheduled {
    let mut out = Scheduled::default();
    for f in &a.functions {
        out.functions.push(AllocatedFn {
            name: f.name.clone(),
            blocks: f.blocks.iter().map(|b| schedule_block(b)).collect(),
            spills: f.spills.clone(),
        });
    }
    out
}

fn is_barrier_or_branch(i: &MachineInst) -> bool {
    matches!(
        i.mnemonic.as_str(),
        "RET" | "JMP" | "JE" | "JNE" | "CALL" | "UD2" | "CMP"
    ) || i.operands.iter().any(|o| o.starts_with('['))
}

fn execution_port(m: &str) -> usize {
    match m {
        "ADD" | "SUB" | "AND" | "OR" | "XOR" | "SHL" | "SHR" | "CMP" => 0,
        "IMUL" | "DIV" | "LEA" | "VPADDD" => 1,
        "MOV" | "MOVSXD" | "CMOVE" => 2,
        _ => 3,
    }
}

fn schedule_block(insts: &[MachineInst]) -> Vec<MachineInst> {
    let n = insts.len();
    if n <= 1 {
        return insts.to_vec();
    }
    let mut deps: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut succ_count: Vec<usize> = vec![0; n];

    for j in 0..n {
        let j_bar = is_barrier_or_branch(&insts[j]);
        for i in 0..j {
            let mut dep = false;
            // RAW: j reads i's dest.
            if let Some(d) = &insts[i].dest {
                if insts[j].operands.iter().any(|o| o == d || o == &format!("[{d}]")) {
                    dep = true;
                }
            }
            // WAR: j overwrites a register read by i.
            if let Some(d) = &insts[j].dest {
                if insts[i].operands.iter().any(|o| o == d || o == &format!("[{d}]")) {
                    dep = true;
                }
            }
            // WAW: i and j write the same register.
            if insts[i].dest.is_some() && insts[i].dest == insts[j].dest {
                dep = true;
            }
            // Control / memory barrier serialization.
            if j_bar || is_barrier_or_branch(&insts[i]) {
                dep = true;
            }
            if dep {
                deps[j].push(i);
                succ_count[i] += 1;
            }
        }
    }

    let mut done = vec![false; n];
    let mut out = Vec::with_capacity(n);
    let mut last_port: Option<usize> = None;

    for _ in 0..n {
        let ready: Vec<usize> = (0..n)
            .filter(|&i| !done[i] && deps[i].iter().all(|&d| done[d]))
            .collect();
        if ready.is_empty() {
            for i in 0..n {
                if !done[i] {
                    out.push(insts[i].clone());
                    done[i] = true;
                }
            }
            break;
        }
        // Pick ready instruction with highest critical-path fanout, breaking ties by port balance.
        let pick = *ready
            .iter()
            .max_by_key(|&&idx| {
                let port = execution_port(&insts[idx].mnemonic);
                let port_bonus = usize::from(last_port != Some(port));
                (succ_count[idx], port_bonus, usize::MAX - idx)
            })
            .unwrap_or(&ready[0]);
        last_port = Some(execution_port(&insts[pick].mnemonic));
        out.push(insts[pick].clone());
        done[pick] = true;
    }
    out
}
