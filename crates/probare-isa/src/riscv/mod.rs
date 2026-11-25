//! RV64GC semantics (Base I + M + A + F + D + C extensions).
pub mod instr;
pub mod state;
pub mod verify;

pub use instr::RiscV64Semantics;
pub use state::RiscVState;
