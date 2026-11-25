//! RV64 state: 32 GPRs (x0 hardwired to 0), 32 FPRs, PC, CSRs, byte-addressed memory.
use std::collections::HashMap;

/// RISC-V 64-bit architectural machine state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiscVState {
    pub x: [u64; 32],
    pub f: [u32; 32],
    pub fd: [u64; 32],
    pub pc: u64,
    pub csr: HashMap<String, u64>,
    pub mem: HashMap<u64, u8>,
}

impl Default for RiscVState {
    fn default() -> Self {
        Self::new()
    }
}

impl RiscVState {
    /// Reset state: x0 = 0, pc = 0x8000_0000, architectural CSRs zero-initialized.
    pub fn new() -> RiscVState {
        let mut s = RiscVState {
            x: [0; 32],
            f: [0; 32],
            fd: [0; 32],
            pc: 0x8000_0000,
            csr: HashMap::new(),
            mem: HashMap::new(),
        };
        for c in [
            "mstatus", "mie", "mip", "mtvec", "mscratch", "mepc", "mcause", "mtval", "satp",
            "sstatus", "sie", "sip", "stvec", "sscratch", "sepc", "scause", "stval", "fflags",
            "frm", "fcsr", "cycle", "instret",
        ] {
            s.csr.insert(c.into(), 0);
        }
        s
    }

    /// Read GPR (`x0` hardwired to `0`).
    pub fn gpr(&self, i: usize) -> u64 {
        if i == 0 || i >= 32 {
            0
        } else {
            self.x[i]
        }
    }

    /// Write GPR (`x0` writes are silently discarded).
    pub fn set_gpr(&mut self, i: usize, v: u64) {
        if i != 0 && i < 32 {
            self.x[i] = v;
        }
    }

    /// Read a CSR value (returns `0` if absent).
    pub fn read_csr(&self, name: &str) -> u64 {
        self.csr.get(name).copied().unwrap_or(0)
    }

    /// Write a CSR value.
    pub fn write_csr(&mut self, name: &str, v: u64) {
        self.csr.insert(name.to_string(), v);
    }

    /// Little-endian load of `bytes` (1, 2, 4, or 8) from memory.
    pub fn load_le(&self, addr: u64, bytes: usize) -> u64 {
        let mut acc = 0u64;
        for i in 0..bytes.min(8) {
            let b = self.mem.get(&addr.wrapping_add(i as u64)).copied().unwrap_or(0);
            acc |= (b as u64) << (i * 8);
        }
        acc
    }

    /// Little-endian store of `bytes` (1, 2, 4, or 8) to memory.
    pub fn store_le(&mut self, addr: u64, val: u64, bytes: usize) {
        for i in 0..bytes.min(8) {
            let b = ((val >> (i * 8)) & 0xFF) as u8;
            self.mem.insert(addr.wrapping_add(i as u64), b);
        }
    }
}
