//! Minimal arbitrary-precision unsigned and signed integers for SMT bitvector arithmetic up to 1026 bits.
//! Zero dynamic heap bloat when possible, pure algorithmic representation.

use std::fmt;

/// An arbitrary-precision bitvector literal value (up to 1026 bits).
/// Backed by 64-bit limbs in little-endian order.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BigBv {
    /// 64-bit limbs, least significant limb first.
    pub limbs: Vec<u64>,
}

impl BigBv {
    /// Zero.
    pub fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    /// From standard u64.
    pub fn from_u64(val: u64) -> Self {
        if val == 0 {
            Self::zero()
        } else {
            Self { limbs: vec![val] }
        }
    }

    /// From u128.
    pub fn from_u128(val: u128) -> Self {
        let lo = val as u64;
        let hi = (val >> 64) as u64;
        if hi == 0 {
            Self::from_u64(lo)
        } else {
            Self {
                limbs: vec![lo, hi],
            }
        }
    }

    /// Parses from decimal or hex string (supports negative signs via two's complement).
    pub fn parse_str(s: &str, width: u32) -> Result<Self, String> {
        let s = s.trim();
        if s.is_empty() {
            return Err("empty integer string".into());
        }
        let (neg, s) = if let Some(stripped) = s.strip_prefix('-') {
            (true, stripped)
        } else {
            (false, s)
        };

        let mut res = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            Self::from_hex_str(hex)?
        } else {
            Self::from_dec_str(s)?
        };

        res.mask_to_width(width);
        if neg {
            res = res.twos_complement(width);
        }
        Ok(res)
    }

    /// From hex string.
    pub fn from_hex_str(s: &str) -> Result<Self, String> {
        let mut limbs = Vec::new();
        let bytes = s.as_bytes();
        let mut i = bytes.len();
        while i > 0 {
            let start = if i >= 16 { i - 16 } else { 0 };
            let chunk = &s[start..i];
            let limb = u64::from_str_radix(chunk, 16)
                .map_err(|e| format!("invalid hex '{chunk}': {e}"))?;
            limbs.push(limb);
            i = start;
        }
        let mut bv = Self { limbs };
        bv.normalize();
        Ok(bv)
    }

    /// From decimal string using standard base-10 accumulator.
    pub fn from_dec_str(s: &str) -> Result<Self, String> {
        let mut res = Self::zero();
        let ten = 10u64;
        for b in s.bytes() {
            if !b.is_ascii_digit() {
                return Err(format!("invalid decimal digit '{}'", b as char));
            }
            let digit = (b - b'0') as u64;
            res.mul_u64(ten);
            res.add_u64(digit);
        }
        Ok(res)
    }

    /// Multiplies self by a single u64.
    pub fn mul_u64(&mut self, m: u64) {
        if m == 0 || self.limbs.is_empty() {
            self.limbs.clear();
            return;
        }
        let mut carry = 0u128;
        for limb in &mut self.limbs {
            let prod = (*limb as u128) * (m as u128) + carry;
            *limb = prod as u64;
            carry = prod >> 64;
        }
        if carry > 0 {
            self.limbs.push(carry as u64);
        }
    }

    /// Adds a single u64.
    pub fn add_u64(&mut self, a: u64) {
        if a == 0 {
            return;
        }
        if self.limbs.is_empty() {
            self.limbs.push(a);
            return;
        }
        let mut carry = a as u128;
        for limb in &mut self.limbs {
            let sum = (*limb as u128) + carry;
            *limb = sum as u64;
            carry = sum >> 64;
            if carry == 0 {
                break;
            }
        }
        if carry > 0 {
            self.limbs.push(carry as u64);
        }
    }

    /// Strips trailing zero limbs.
    pub fn normalize(&mut self) {
        while let Some(&0) = self.limbs.last() {
            self.limbs.pop();
        }
    }

    /// Masks value to `width` bits.
    pub fn mask_to_width(&mut self, width: u32) {
        let num_limbs = (width as usize).div_ceil(64);
        if self.limbs.len() > num_limbs {
            self.limbs.truncate(num_limbs);
        }
        let rem = (width % 64) as usize;
        if rem != 0 && self.limbs.len() == num_limbs {
            let mask = (1u64 << rem) - 1;
            self.limbs[num_limbs - 1] &= mask;
        }
        self.normalize();
    }

    /// Computes two's complement negation: `(~self + 1) & mask(width)`.
    pub fn twos_complement(&self, width: u32) -> Self {
        let num_limbs = (width as usize).div_ceil(64);
        let mut inverted_limbs = Vec::with_capacity(num_limbs);
        for i in 0..num_limbs {
            let limb = if i < self.limbs.len() {
                self.limbs[i]
            } else {
                0
            };
            inverted_limbs.push(!limb);
        }
        let mut res = Self {
            limbs: inverted_limbs,
        };
        res.add_u64(1);
        res.mask_to_width(width);
        res
    }

    /// Emits hexadecimal SMT-LIB2 bitvector string `#x...` formatted to exact width.
    pub fn to_smt_hex(&self, width: u32) -> String {
        let hex_digits = (width as usize).div_ceil(4);
        let mut s = String::new();
        let num_limbs = (width as usize).div_ceil(64);
        for i in (0..num_limbs).rev() {
            let limb = if i < self.limbs.len() {
                self.limbs[i]
            } else {
                0
            };
            s.push_str(&format!("{:016x}", limb));
        }
        // Truncate or pad to exact hex_digits from the right
        match s.len().cmp(&hex_digits) {
            std::cmp::Ordering::Greater => {
                s = s[s.len() - hex_digits..].to_string();
            }
            std::cmp::Ordering::Less => {
                s = format!("{:0>width$}", s, width = hex_digits);
            }
            std::cmp::Ordering::Equal => {}
        }
        format!("#x{s}")
    }

    /// As u64 (if fits).
    pub fn as_u64(&self) -> u64 {
        self.limbs.first().copied().unwrap_or(0)
    }

    /// As i128 (if fits).
    pub fn as_i128(&self) -> i128 {
        let lo = self.as_u64() as u128;
        let hi = self.limbs.get(1).copied().unwrap_or(0) as u128;
        (lo | (hi << 64)) as i128
    }
}

impl fmt::Debug for BigBv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BigBv({})", self.to_smt_hex(64))
    }
}

impl fmt::Display for BigBv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_smt_hex(64))
    }
}

impl From<u64> for BigBv {
    fn from(v: u64) -> Self {
        Self::from_u64(v)
    }
}

impl From<u128> for BigBv {
    fn from(v: u128) -> Self {
        Self::from_u128(v)
    }
}

impl From<i128> for BigBv {
    fn from(v: i128) -> Self {
        if v >= 0 {
            Self::from_u128(v as u128)
        } else {
            let mut b = Self::from_u128((-v) as u128);
            b = b.twos_complement(128);
            b
        }
    }
}
