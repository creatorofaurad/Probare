//! x86-64 architectural state: 16 GPRs, XMM/ZMM/MMX, RFLAGS, RIP, segments, CR/DR, MSRs, memory.
use std::collections::HashMap;

/// RFLAGS bit positions (Intel SDM Vol. 1, Section 3.4.3).
pub const CF: u32 = 0;
pub const PF: u32 = 2;
pub const AF: u32 = 4;
pub const ZF: u32 = 6;
pub const SF: u32 = 7;
pub const IF: u32 = 9;
pub const DF: u32 = 10;
pub const OF: u32 = 11;

/// 512-bit vector register (8 x u64 lanes) — pure Rust, zero unsafe.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct u512(pub [u64; 8]);

/// x86-64 architectural machine state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct X86State {
    pub gpr: [u64; 16],
    pub xmm: [u128; 16],
    pub zmm: [u512; 32],
    pub mmx: [u64; 8],
    pub rflags: u64,
    pub rip: u64,
    pub seg: [u16; 6],
    pub cr: [u64; 5],
    pub dr: [u64; 8],
    pub msr: HashMap<u32, u64>,
    pub mem: HashMap<u64, u8>,
}

impl Default for X86State {
    fn default() -> Self {
        Self::new()
    }
}

impl X86State {
    /// Reset state with RFLAGS bit 1 (reserved) set to 1 (`0x2`).
    pub fn new() -> X86State {
        X86State {
            gpr: [0; 16],
            xmm: [0; 16],
            zmm: [u512([0; 8]); 32],
            mmx: [0; 8],
            rflags: 0x2,
            rip: 0,
            seg: [0; 6],
            cr: [0; 5],
            dr: [0; 8],
            msr: HashMap::new(),
            mem: HashMap::new(),
        }
    }

    /// Read a flag bit from RFLAGS.
    pub fn flag(&self, bit: u32) -> bool {
        (self.rflags >> bit) & 1 != 0
    }

    /// Set or clear a flag bit in RFLAGS while keeping reserved bit 1 set.
    pub fn set_flag(&mut self, bit: u32, v: bool) {
        if bit == 1 {
            self.rflags |= 0x2;
            return;
        }
        if v {
            self.rflags |= 1u64 << bit;
        } else {
            self.rflags &= !(1u64 << bit);
        }
        self.rflags |= 0x2;
    }

    /// Little-endian load of `bytes` (1..=8) from byte-addressed memory.
    pub fn load_le(&self, addr: u64, bytes: usize) -> u64 {
        let mut acc = 0u64;
        for i in 0..bytes.min(8) {
            let b = self.mem.get(&addr.wrapping_add(i as u64)).copied().unwrap_or(0);
            acc |= (b as u64) << (i * 8);
        }
        acc
    }

    /// Little-endian store of `bytes` (1..=8) to byte-addressed memory.
    pub fn store_le(&mut self, addr: u64, val: u64, bytes: usize) {
        for i in 0..bytes.min(8) {
            self.mem
                .insert(addr.wrapping_add(i as u64), ((val >> (i * 8)) & 0xff) as u8);
        }
    }
}
