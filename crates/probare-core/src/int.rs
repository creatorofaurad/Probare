//! Fixed-width integer types of Probare-core (spec section 2.1).

/// A fixed-width integer type. Only 8, 16, 32 and 64 bits exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IntTy {
    bits: u8,
    signed: bool,
}

impl IntTy {
    /// `u8`
    pub const U8: IntTy = IntTy {
        bits: 8,
        signed: false,
    };
    /// `u16`
    pub const U16: IntTy = IntTy {
        bits: 16,
        signed: false,
    };
    /// `u32`
    pub const U32: IntTy = IntTy {
        bits: 32,
        signed: false,
    };
    /// `u64`
    pub const U64: IntTy = IntTy {
        bits: 64,
        signed: false,
    };
    /// `i8`
    pub const I8: IntTy = IntTy {
        bits: 8,
        signed: true,
    };
    /// `i16`
    pub const I16: IntTy = IntTy {
        bits: 16,
        signed: true,
    };
    /// `i32`
    pub const I32: IntTy = IntTy {
        bits: 32,
        signed: true,
    };
    /// `i64`
    pub const I64: IntTy = IntTy {
        bits: 64,
        signed: true,
    };

    /// Builds an integer type; returns `None` for unsupported widths.
    pub const fn new(bits: u8, signed: bool) -> Option<IntTy> {
        match bits {
            8 | 16 | 32 | 64 => Some(IntTy { bits, signed }),
            _ => None,
        }
    }

    /// Width in bits.
    pub const fn bits(self) -> u8 {
        self.bits
    }

    /// True for `i8`..`i64`.
    pub const fn is_signed(self) -> bool {
        self.signed
    }

    /// Smallest representable value.
    pub const fn min(self) -> i128 {
        if self.signed {
            -(1i128 << ((self.bits as u32) - 1))
        } else {
            0
        }
    }

    /// Largest representable value.
    pub const fn max(self) -> i128 {
        if self.signed {
            (1i128 << ((self.bits as u32) - 1)) - 1
        } else {
            (1i128 << (self.bits as u32)) - 1
        }
    }

    /// True when `v` fits in this type.
    pub const fn contains(self, v: i128) -> bool {
        v >= self.min() && v <= self.max()
    }

    /// Source-level name, e.g. `"u8"`.
    pub const fn name(self) -> &'static str {
        match (self.signed, self.bits) {
            (false, 8) => "u8",
            (false, 16) => "u16",
            (false, 32) => "u32",
            (false, 64) => "u64",
            (true, 8) => "i8",
            (true, 16) => "i16",
            (true, 32) => "i32",
            (true, 64) => "i64",
            _ => "invalid",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_exact() {
        assert_eq!((IntTy::U8.min(), IntTy::U8.max()), (0, 255));
        assert_eq!((IntTy::I8.min(), IntTy::I8.max()), (-128, 127));
        assert_eq!((IntTy::I16.min(), IntTy::I16.max()), (-32768, 32767));
        assert_eq!(IntTy::U32.max(), 4_294_967_295);
        assert_eq!(IntTy::I64.min(), i64::MIN as i128);
        assert_eq!(IntTy::I64.max(), i64::MAX as i128);
        assert_eq!(IntTy::U64.max(), u64::MAX as i128);
    }

    #[test]
    fn contains_matches_bounds() {
        assert!(IntTy::U8.contains(255));
        assert!(!IntTy::U8.contains(256));
        assert!(!IntTy::U8.contains(-1));
        assert!(IntTy::I8.contains(-128));
        assert!(!IntTy::I8.contains(-129));
    }

    #[test]
    fn only_supported_widths() {
        assert_eq!(IntTy::new(8, true), Some(IntTy::I8));
        assert_eq!(IntTy::new(12, false), None);
    }
}
