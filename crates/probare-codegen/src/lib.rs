//! Verified code generation pipeline:
//! SSA MIR -> 10 refinement-carrying optimization passes -> isel -> regalloc -> schedule -> ELF64.
#![forbid(unsafe_code)]

pub mod elf;
pub mod isel;
pub mod mir;
pub mod optimize;
pub mod regalloc;
pub mod schedule;
#[cfg(test)]
mod tests;

pub use mir::{BlockId, Mir, MirFn, Op, ValueId};
pub use optimize::{optimize_all, PassProof};

/// Full verified pipeline: MIR -> ELF64 bytes + 10-pass refinement proof chain.
pub fn codegen(m: &Mir) -> (Vec<u8>, Vec<PassProof>) {
    let (opt, proofs) = optimize_all(m);
    let selected = isel::select(&opt);
    let allocated = regalloc::allocate(&selected);
    let scheduled = schedule::schedule(&allocated);
    let bytes = elf::emit(&scheduled);
    (bytes, proofs)
}
