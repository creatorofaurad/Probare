//! ARMv9-A architectural state: 31 GPRs + SP, 32x128-bit V regs, PC, PSTATE (NZCV),
//! system registers, byte-addressed memory, and L1/L2/L3 cache hierarchy models.
use std::collections::HashMap;

/// PSTATE NZCV bit positions (ARM ARM C5.2.19).
pub const NZCV_N: u32 = 31;
pub const NZCV_Z: u32 = 30;
pub const NZCV_C: u32 = 29;
pub const NZCV_V: u32 = 28;

/// ARMv9-A machine state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmState {
    pub x: [u64; 31],
    pub sp: u64,
    pub v: [u128; 32],
    pub pc: u64,
    pub pstate: u64,
    pub fpcr: u64,
    pub fpscr: u64,
    pub sys: HashMap<String, u64>,
    pub mem: HashMap<u64, u8>,
    pub cache_l1: HashMap<u64, u64>,
    pub cache_l2: HashMap<u64, u64>,
    pub cache_l3: HashMap<u64, u64>,
}

impl Default for ArmState {
    fn default() -> Self {
        Self::new()
    }
}

impl ArmState {
    /// Reset ARMv9 state with canonical EL1 system registers present.
    pub fn new() -> ArmState {
        let mut s = ArmState {
            x: [0; 31],
            sp: 0,
            v: [0; 32],
            pc: 0,
            pstate: 0,
            fpcr: 0,
            fpscr: 0,
            sys: HashMap::new(),
            mem: HashMap::new(),
            cache_l1: HashMap::new(),
            cache_l2: HashMap::new(),
            cache_l3: HashMap::new(),
        };
        for r in [
            "SCTLR", "TTBR0", "TTBR1", "MAIR", "TCR", "VBAR_EL1", "ELR_EL1", "SPSR_EL1",
            "ESR_EL1", "FAR_EL1",
        ] {
            s.sys.insert(r.into(), 0);
        }
        s
    }

    /// Read X register (`0..=30` -> `x[i]`, `31` -> `sp`).
    pub fn gpr(&self, i: usize) -> u64 {
        if i < 31 {
            self.x[i]
        } else {
            self.sp
        }
    }

    /// Write X register (`0..=30` -> `x[i]`, `31` -> `sp`).
    pub fn set_gpr(&mut self, i: usize, v: u64) {
        match i.cmp(&31) {
            std::cmp::Ordering::Less => self.x[i] = v,
            std::cmp::Ordering::Equal => self.sp = v,
            std::cmp::Ordering::Greater => {}
        }
    }

    /// Read a PSTATE flag bit (`NZCV_N`, `NZCV_Z`, `NZCV_C`, `NZCV_V`).
    pub fn pstate_flag(&self, bit: u32) -> bool {
        (self.pstate >> bit) & 1 != 0
    }

    /// Update the four NZCV bits inside `pstate`, preserving all other PSTATE bits.
    pub fn set_nzcv(&mut self, n: bool, z: bool, c: bool, v: bool) {
        for (bit, val) in [(NZCV_N, n), (NZCV_Z, z), (NZCV_C, c), (NZCV_V, v)] {
            if val {
                self.pstate |= 1u64 << bit;
            } else {
                self.pstate &= !(1u64 << bit);
            }
        }
    }

    /// Little-endian load of `bytes` (1..=8) from memory.
    pub fn load_le(&self, addr: u64, bytes: usize) -> u64 {
        let mut acc = 0u64;
        for i in 0..bytes.min(8) {
            let b = self.mem.get(&addr.wrapping_add(i as u64)).copied().unwrap_or(0);
            acc |= (b as u64) << (i * 8);
        }
        acc
    }

    /// Little-endian store of `bytes` (1..=8) to memory.
    pub fn store_le(&mut self, addr: u64, val: u64, bytes: usize) {
        for i in 0..bytes.min(8) {
            self.mem
                .insert(addr.wrapping_add(i as u64), ((val >> (i * 8)) & 0xff) as u8);
        }
    }
}
