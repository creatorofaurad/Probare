//! Diligence Gate 3/5: Physical Host x86-64 CPU Silicon Golden ISA Oracle.
//!
//! Compiles and executes real x86-64 inline assembly (`addq`, `subq`, `addl`, `subl`,
//! `andq`, `orq`, `xorq`, `shlq`, `shrq` + `pushfq; popq`) directly on the host
//! x86-64 processor and verifies 100% bit-exact agreement on BOTH result values AND
//! all Intel SDM architecturally defined RFLAGS bits (`CF`, `PF`, `AF`, `ZF`, `SF`, `OF`)
//! against `probare_isa::x86::instr`.

use std::process::Command;

use probare_isa::x86::instr::{add_flags, logic_flags, shl_flags, shr_flags, sub_flags, Flags};
use probare_isa::x86::state::{AF, CF, OF, PF, SF, ZF};

fn flags_from_rflags(rflags: u64) -> Flags {
    Flags {
        cf: (rflags >> CF) & 1 != 0,
        pf: (rflags >> PF) & 1 != 0,
        af: (rflags >> AF) & 1 != 0,
        zf: (rflags >> ZF) & 1 != 0,
        sf: (rflags >> SF) & 1 != 0,
        of: (rflags >> OF) & 1 != 0,
    }
}

#[test]
fn x86_64_isa_matches_physical_host_silicon_pushfq() {
    let tmp_dir = std::env::temp_dir().join(format!("probare_isa_silicon_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let c_path = tmp_dir.join("x86_silicon_oracle.c");
    let bin_path = tmp_dir.join("x86_silicon_oracle");

    let oracle_c = r#"
#include <stdint.h>
#include <stdio.h>

typedef struct {
    uint64_t res;
    uint64_t flags;
} hw_out_t;

static hw_out_t hw_add64(uint64_t a, uint64_t b) {
    uint64_t r = a, f = 0;
    __asm__ __volatile__(
        "addq %2, %0\n\t"
        "pushfq\n\t"
        "popq %1\n\t"
        : "+r"(r), "=r"(f)
        : "r"(b)
        : "cc"
    );
    hw_out_t o = { r, f };
    return o;
}

static hw_out_t hw_sub64(uint64_t a, uint64_t b) {
    uint64_t r = a, f = 0;
    __asm__ __volatile__(
        "subq %2, %0\n\t"
        "pushfq\n\t"
        "popq %1\n\t"
        : "+r"(r), "=r"(f)
        : "r"(b)
        : "cc"
    );
    hw_out_t o = { r, f };
    return o;
}

static hw_out_t hw_add32(uint32_t a, uint32_t b) {
    uint32_t r = a;
    uint64_t f = 0;
    __asm__ __volatile__(
        "addl %2, %0\n\t"
        "pushfq\n\t"
        "popq %1\n\t"
        : "+r"(r), "=r"(f)
        : "r"(b)
        : "cc"
    );
    hw_out_t o = { (uint64_t)r, f };
    return o;
}

static hw_out_t hw_sub32(uint32_t a, uint32_t b) {
    uint32_t r = a;
    uint64_t f = 0;
    __asm__ __volatile__(
        "subl %2, %0\n\t"
        "pushfq\n\t"
        "popq %1\n\t"
        : "+r"(r), "=r"(f)
        : "r"(b)
        : "cc"
    );
    hw_out_t o = { (uint64_t)r, f };
    return o;
}

static hw_out_t hw_and64(uint64_t a, uint64_t b) {
    uint64_t r = a, f = 0;
    __asm__ __volatile__(
        "andq %2, %0\n\t"
        "pushfq\n\t"
        "popq %1\n\t"
        : "+r"(r), "=r"(f)
        : "r"(b)
        : "cc"
    );
    hw_out_t o = { r, f };
    return o;
}

static hw_out_t hw_or64(uint64_t a, uint64_t b) {
    uint64_t r = a, f = 0;
    __asm__ __volatile__(
        "orq %2, %0\n\t"
        "pushfq\n\t"
        "popq %1\n\t"
        : "+r"(r), "=r"(f)
        : "r"(b)
        : "cc"
    );
    hw_out_t o = { r, f };
    return o;
}

static hw_out_t hw_xor64(uint64_t a, uint64_t b) {
    uint64_t r = a, f = 0;
    __asm__ __volatile__(
        "xorq %2, %0\n\t"
        "pushfq\n\t"
        "popq %1\n\t"
        : "+r"(r), "=r"(f)
        : "r"(b)
        : "cc"
    );
    hw_out_t o = { r, f };
    return o;
}

static hw_out_t hw_shl64(uint64_t a, uint8_t cnt) {
    uint64_t r = a, f = 0;
    __asm__ __volatile__(
        "shlq %%cl, %0\n\t"
        "pushfq\n\t"
        "popq %1\n\t"
        : "+r"(r), "=r"(f)
        : "c"(cnt)
        : "cc"
    );
    hw_out_t o = { r, f };
    return o;
}

static hw_out_t hw_shr64(uint64_t a, uint8_t cnt) {
    uint64_t r = a, f = 0;
    __asm__ __volatile__(
        "shrq %%cl, %0\n\t"
        "pushfq\n\t"
        "popq %1\n\t"
        : "+r"(r), "=r"(f)
        : "c"(cnt)
        : "cc"
    );
    hw_out_t o = { r, f };
    return o;
}

static uint64_t next_u64(uint64_t *s) {
    uint64_t x = *s;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *s = x;
    return x;
}

int main(void) {
    uint64_t edges[10] = {
        0ULL, 1ULL, 0xfULL, 0x10ULL, 0x7fffffffULL, 0x80000000ULL,
        0xffffffffULL, 0x7fffffffffffffffULL, 0x8000000000000000ULL, 0xffffffffffffffffULL
    };
    uint64_t st = 0x243f6a8885a308d3ULL;

    for (int i = 0; i < 80; i++) {
        uint64_t a = (i < 10) ? edges[i] : next_u64(&st);
        uint64_t b = (i < 10) ? edges[(i * 3 + 1) % 10] : next_u64(&st);
        uint8_t cnt = (i < 10) ? (uint8_t)((i % 2 == 0) ? 1 : (i * 6 + 1)) : (uint8_t)((next_u64(&st) % 63ULL) + 1ULL);

        hw_out_t o;
        o = hw_add64(a, b); printf("ADD64 %016llx %016llx %016llx %016llx\n", (unsigned long long)a, (unsigned long long)b, (unsigned long long)o.res, (unsigned long long)o.flags);
        o = hw_sub64(a, b); printf("SUB64 %016llx %016llx %016llx %016llx\n", (unsigned long long)a, (unsigned long long)b, (unsigned long long)o.res, (unsigned long long)o.flags);
        o = hw_add32((uint32_t)a, (uint32_t)b); printf("ADD32 %016llx %016llx %016llx %016llx\n", (unsigned long long)(uint32_t)a, (unsigned long long)(uint32_t)b, (unsigned long long)o.res, (unsigned long long)o.flags);
        o = hw_sub32((uint32_t)a, (uint32_t)b); printf("SUB32 %016llx %016llx %016llx %016llx\n", (unsigned long long)(uint32_t)a, (unsigned long long)(uint32_t)b, (unsigned long long)o.res, (unsigned long long)o.flags);
        o = hw_and64(a, b); printf("AND64 %016llx %016llx %016llx %016llx\n", (unsigned long long)a, (unsigned long long)b, (unsigned long long)o.res, (unsigned long long)o.flags);
        o = hw_or64(a, b);  printf("OR64 %016llx %016llx %016llx %016llx\n",  (unsigned long long)a, (unsigned long long)b, (unsigned long long)o.res, (unsigned long long)o.flags);
        o = hw_xor64(a, b); printf("XOR64 %016llx %016llx %016llx %016llx\n", (unsigned long long)a, (unsigned long long)b, (unsigned long long)o.res, (unsigned long long)o.flags);
        o = hw_shl64(a, cnt); printf("SHL64 %016llx %016llx %016llx %016llx\n", (unsigned long long)a, (unsigned long long)cnt, (unsigned long long)o.res, (unsigned long long)o.flags);
        o = hw_shr64(a, cnt); printf("SHR64 %016llx %016llx %016llx %016llx\n", (unsigned long long)a, (unsigned long long)cnt, (unsigned long long)o.res, (unsigned long long)o.flags);
    }
    return 0;
}
"#;
    std::fs::write(&c_path, oracle_c).expect("write oracle C");

    let cc = Command::new("/usr/bin/gcc")
        .args(["-O2", c_path.to_str().unwrap(), "-o", bin_path.to_str().unwrap()])
        .output()
        .expect("compile x86 silicon oracle");
    assert!(
        cc.status.success(),
        "gcc failed compiling x86 oracle:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );

    let run = Command::new(&bin_path).output().expect("run x86 silicon oracle");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    assert!(run.status.success(), "x86 silicon oracle exited non-zero");

    let stdout = String::from_utf8_lossy(&run.stdout);
    let mut checked = 0usize;

    for line in stdout.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() != 5 {
            continue;
        }
        let op = parts[0];
        let a = u64::from_str_radix(parts[1], 16).expect("hex a");
        let b = u64::from_str_radix(parts[2], 16).expect("hex b");
        let hw_res = u64::from_str_radix(parts[3], 16).expect("hex res");
        let hw_rflags = u64::from_str_radix(parts[4], 16).expect("hex flags");
        let hw_f = flags_from_rflags(hw_rflags);

        match op {
            "ADD64" => {
                assert_eq!(a.wrapping_add(b), hw_res, "ADD64 result mismatch");
                let m = add_flags(a, b, 64);
                assert_eq!(m, hw_f, "ADD64 flags mismatch for a={a:#x} b={b:#x}");
            }
            "SUB64" => {
                assert_eq!(a.wrapping_sub(b), hw_res, "SUB64 result mismatch");
                let m = sub_flags(a, b, 64);
                assert_eq!(m, hw_f, "SUB64 flags mismatch for a={a:#x} b={b:#x}");
            }
            "ADD32" => {
                assert_eq!((a as u32).wrapping_add(b as u32) as u64, hw_res, "ADD32 result mismatch");
                let m = add_flags(a, b, 32);
                assert_eq!(m, hw_f, "ADD32 flags mismatch for a={a:#x} b={b:#x}");
            }
            "SUB32" => {
                assert_eq!((a as u32).wrapping_sub(b as u32) as u64, hw_res, "SUB32 result mismatch");
                let m = sub_flags(a, b, 32);
                assert_eq!(m, hw_f, "SUB32 flags mismatch for a={a:#x} b={b:#x}");
            }
            "AND64" | "OR64" | "XOR64" => {
                let r = match op {
                    "AND64" => a & b,
                    "OR64" => a | b,
                    _ => a ^ b,
                };
                assert_eq!(r, hw_res, "{op} result mismatch");
                let m = logic_flags(r, 64);
                // Intel SDM Vol. 2: AF is architecturally undefined for AND/OR/XOR.
                assert_eq!((m.cf, m.pf, m.zf, m.sf, m.of), (hw_f.cf, hw_f.pf, hw_f.zf, hw_f.sf, hw_f.of),
                    "{op} flags mismatch for a={a:#x} b={b:#x}");
            }
            "SHL64" => {
                let cnt = b as u32;
                assert_eq!(a.wrapping_shl(cnt), hw_res, "SHL64 result mismatch");
                let m = shl_flags(a, cnt, 64);
                assert_eq!((m.cf, m.pf, m.zf, m.sf), (hw_f.cf, hw_f.pf, hw_f.zf, hw_f.sf),
                    "SHL64 flags mismatch for a={a:#x} cnt={cnt}");
                if cnt == 1 {
                    assert_eq!(m.of, hw_f.of, "SHL64 count=1 OF mismatch for a={a:#x}");
                }
            }
            "SHR64" => {
                let cnt = b as u32;
                assert_eq!(a.wrapping_shr(cnt), hw_res, "SHR64 result mismatch");
                let m = shr_flags(a, cnt, 64);
                assert_eq!((m.cf, m.pf, m.zf, m.sf), (hw_f.cf, hw_f.pf, hw_f.zf, hw_f.sf),
                    "SHR64 flags mismatch for a={a:#x} cnt={cnt}");
                if cnt == 1 {
                    assert_eq!(m.of, hw_f.of, "SHR64 count=1 OF mismatch for a={a:#x}");
                }
            }
            _ => panic!("unexpected op {op}"),
        }
        checked += 1;
    }

    assert_eq!(checked, 720, "expected 80 x 9 = 720 physical hardware ISA checks");
    eprintln!(
        "[DILIGENCE 3/5] Physical host x86-64 CPU silicon golden oracle: {checked}/{checked} (100.0%) bit-exact result + RFLAGS parity"
    );
}
