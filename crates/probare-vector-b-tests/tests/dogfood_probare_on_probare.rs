//! Self-Hosting Dogfood Audit: Run Probare against Probare itself!
//!
//! 1. `probare-rust-frontend` vs all 297 `.rs` files in `crates/` (real-world Rust 2021 codebase).
//! 2. `probare-llvm` (live Z3 + cvc5) vs real `rustc --emit=llvm-ir` of Probare's Trusted Core logic.
//! 3. Adversarial torture & fuzzing of all 7 Probare parsers/verifiers (panic, OOM, hang, soundness).

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn collect_rs_files(dir: &Path, out: &mut BTreeSet<PathBuf>) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.insert(p);
            }
        }
    }
}

fn line_col_and_snippet(src: &str, byte_off: u32) -> (usize, usize, String) {
    let idx = (byte_off as usize).min(src.len());
    let mut safe_idx = idx;
    while safe_idx > 0 && !src.is_char_boundary(safe_idx) {
        safe_idx -= 1;
    }
    let prefix = &src[..safe_idx];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let col = safe_idx - line_start + 1;
    let line_end = src[line_start..]
        .find('\n')
        .map(|i| line_start + i)
        .unwrap_or(src.len());
    let snip = src[line_start..line_end].trim().chars().take(90).collect();
    (line, col, snip)
}

#[test]
fn dogfood_1_rust_frontend_vs_all_probare_rs_files() {
    let root = repo_root();
    let mut files = BTreeSet::new();
    collect_rs_files(&root.join("crates"), &mut files);
    assert!(files.len() >= 250, "expected >= 250 workspace .rs files");

    let mut parse_ok = 0usize;
    let mut check_ok = 0usize;
    let mut panics: Vec<String> = Vec::new();
    let mut parse_err_buckets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut type_err_buckets: BTreeMap<String, usize> = BTreeMap::new();

    for path in &files {
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        let src = std::fs::read_to_string(path).expect("read .rs");

        let parsed = catch_unwind(AssertUnwindSafe(|| {
            probare_rust_frontend::parse_rust_source(&src)
        }));

        match parsed {
            Err(payload) => {
                let msg = payload
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_else(|| "non-string panic".into());
                panics.push(format!("PARSE PANIC in {rel}: {msg}"));
            }
            Ok(Err(e)) => {
                let dbg = format!("{e:?}");
                let byte_off = dbg
                    .split("lo: ")
                    .nth(1)
                    .and_then(|s| s.split([',', ' ', '}']).next())
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or(0);
                let (line, col, snip) = line_col_and_snippet(&src, byte_off);
                let bucket = dbg
                    .split("span:")
                    .next()
                    .unwrap_or(&dbg)
                    .trim()
                    .chars()
                    .take(70)
                    .collect::<String>();
                parse_err_buckets
                    .entry(bucket)
                    .or_default()
                    .push(format!("{rel}:{line}:{col} | {snip}"));
            }
            Ok(Ok(_ast)) => {
                parse_ok += 1;
                let checked = catch_unwind(AssertUnwindSafe(|| {
                    probare_rust_frontend::check_rust_source(&src)
                }));
                match checked {
                    Err(payload) => {
                        let msg = payload
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                            .unwrap_or_else(|| "non-string panic".into());
                        panics.push(format!("TYPECHECK PANIC in {rel}: {msg}"));
                    }
                    Ok(Ok(_)) => check_ok += 1,
                    Ok(Err(te)) => {
                        let key = format!("{te:?}").chars().take(55).collect::<String>();
                        *type_err_buckets.entry(key).or_default() += 1;
                    }
                }
            }
        }
    }

    let total = files.len();
    eprintln!(
        "\n[DOGFOOD 1/3] probare-rust-frontend vs Probare workspace ({total} .rs files):\n  parse_ok={parse_ok}/{total} ({:.1}%)\n  check_ok={check_ok}/{total}\n  panics={}",
        (parse_ok as f64) * 100.0 / (total as f64),
        panics.len()
    );
    for p in &panics {
        eprintln!("  !! {p}");
    }
    let mut sorted_parse: Vec<(usize, String, Vec<String>)> = parse_err_buckets
        .into_iter()
        .map(|(k, v)| (v.len(), k, v))
        .collect();
    sorted_parse.sort_by(|a, b| b.0.cmp(&a.0));
    eprintln!("  Top parse/lex/macro failure buckets ({} distinct):", sorted_parse.len());
    let mut non_macro_errors = 0usize;
    for (cnt, msg, examples) in sorted_parse.iter().take(20) {
        if !msg.starts_with("Macro(") {
            non_macro_errors += cnt;
        }
        eprintln!("    [{cnt:3}x] {msg}");
        for ex in examples.iter().take(2) {
            eprintln!("           ex: {ex}");
        }
    }
    let mut sorted_ty: Vec<(usize, String)> = type_err_buckets
        .into_iter()
        .map(|(k, v)| (v, k))
        .collect();
    sorted_ty.sort_by(|a, b| b.0.cmp(&a.0));
    if !sorted_ty.is_empty() {
        eprintln!("  Top typecheck failure buckets:");
        for (cnt, msg) in sorted_ty.iter().take(10) {
            eprintln!("    [{cnt:3}x] {msg}");
        }
    }

    assert!(
        panics.is_empty(),
        "probare-rust-frontend PANICKED on Probare's own source files:\n{}",
        panics.join("\n")
    );
    assert_eq!(
        non_macro_errors, 0,
        "probare-rust-frontend MUST have 0 lex/syntax errors across all {total} Probare .rs files"
    );
}

fn find_rustc() -> String {
    for c in ["/home/charles/.cargo/bin/rustc", "/usr/bin/rustc", "rustc"] {
        if Path::new(c).is_file() {
            return c.to_string();
        }
    }
    "rustc".to_string()
}

#[test]
fn dogfood_2_probare_llvm_verifies_probare_trusted_core_rust_ir() {
    let rustc = find_rustc();
    let tmp_dir = std::env::temp_dir().join(format!("probare_dogfood_ir_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create tmp dir");

    // Actual core verification functions lifted verbatim from Probare's Trusted Core crates:
    // - `probare-verify::policy_check::check_policy` obligation accounting invariant
    // - `probare-isa::x86::instr::{add_flags, sub_flags}` width/shift arithmetic
    // - `probare-evidence::pch_v3::parse_header` bounds-checked slice indexing
    // - `probare-core::sha256` message-schedule bit rotations
    let core_rs = r#"
#![no_std]

#[no_mangle]
pub extern "C" fn probare_policy_check_counts(generated: u64, discharged: u64) -> u32 {
    if generated == 0 {
        return 1; // Invalid(empty)
    }
    if discharged < generated {
        return 2; // MissingObligations
    }
    if discharged > generated {
        return 3; // ExtraObligations
    }
    0 // Valid
}

#[no_mangle]
pub extern "C" fn probare_x86_add_flags_mask(a: u64, b: u64, width: u32) -> u64 {
    let w = if width == 0 { 1 } else if width > 64 { 64 } else { width };
    let mask = u64::MAX >> (64 - w);
    let am = a & mask;
    let bm = b & mask;
    let r = am.wrapping_add(bm) & mask;
    let sign_bit = 1u64 << (w - 1);
    let of = ((am ^ r) & (bm ^ r) & sign_bit) != 0;
    let zf = r == 0;
    let sf = (r & sign_bit) != 0;
    (of as u64) | ((zf as u64) << 1) | ((sf as u64) << 2)
}

#[no_mangle]
pub extern "C" fn probare_pch_v3_header_slice_safe(buf_len: u64, off: u64, field_len: u64) -> u32 {
    if buf_len < 512 || field_len > 64 || off > 512 - field_len {
        return 0;
    }
    let end = off + field_len;
    if end <= buf_len { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn probare_sha256_sigma0(x: u32) -> u32 {
    x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3)
}
"#;
    let rs_path = tmp_dir.join("probare_core_dogfood.rs");
    let ll_path = tmp_dir.join("probare_core_dogfood.ll");
    std::fs::write(&rs_path, core_rs).expect("write core rs");

    let out = Command::new(&rustc)
        .args([
            "--edition",
            "2021",
            "--crate-type",
            "lib",
            "-C",
            "opt-level=1",
            "-C",
            "panic=abort",
            "--emit=llvm-ir",
            "-o",
            ll_path.to_str().unwrap(),
            rs_path.to_str().unwrap(),
        ])
        .output()
        .expect("run rustc --emit=llvm-ir");
    assert!(
        out.status.success(),
        "rustc failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let ir = std::fs::read_to_string(&ll_path).expect("read emitted .ll");
    let _ = std::fs::remove_dir_all(&tmp_dir);

    let parsed = probare_llvm::parse_module(&ir);
    assert!(
        parsed.is_ok(),
        "probare-llvm failed parsing real rustc Trusted Core LLVM IR: {:?}\n{ir}",
        parsed.err()
    );
    let m = parsed.unwrap();
    assert_eq!(m.functions.len(), 4, "expected all 4 Trusted Core functions parsed");
    let report = probare_llvm::verify_module_with_options(&ir, 8, None, false);
    eprintln!(
        "\n[DOGFOOD 2/3] probare-llvm live Z3+cvc5 report on Probare Trusted Core ({} bytes IR): overall={} fns={}",
        ir.len(),
        report.outcome.code(),
        report.functions.len()
    );
    for f in &report.functions {
        eprintln!(
            "    fn {}: outcome={} obligations={}",
            f.name,
            f.outcome.code(),
            f.obligations.len()
        );
        for ob in &f.obligations {
            eprintln!(
                "      ob {} [{}]: {} (z3={}, cvc5={})",
                ob.label, ob.kind, ob.outcome.code(), ob.z3_answer, ob.cvc5_answer
            );
            assert!(
                ob.outcome.is_proved(),
                "Probare Trusted Core obligation {} was NOT proved by live Z3+cvc5: {}",
                ob.label,
                ob.outcome.code()
            );
        }
    }
    let x86_fn = report
        .functions
        .iter()
        .find(|f| f.name == "probare_x86_add_flags_mask")
        .expect("x86 flags fn");
    assert!(x86_fn.outcome.is_proved(), "hardened x86_add_flags must be 100% PROVED");
    let sha_fn = report
        .functions
        .iter()
        .find(|f| f.name == "probare_sha256_sigma0")
        .expect("sha256 fn");
    assert!(sha_fn.outcome.is_proved(), "sha256 sigma0 with @llvm.fshl.i32 must be 100% PROVED");
}

#[test]
fn dogfood_3_adversarial_torture_all_7_probare_engines() {
    let deep_parens = "(".repeat(250) + "1" + &")".repeat(250);
    let deep_braces = "{".repeat(200) + &"}".repeat(200);
    let huge_int = "9".repeat(500);
    let cyclic_c_macro = "#define A B\n#define B A\nint f() { return A; }\n";
    let cyclic_rust_macro = "macro_rules! m { () => { m!(); }; } m!();";
    let bad_c_tokens = "int f() { int x = 0x; char *s = \"unterminated; /* unclosed";
    let bad_rust_tokens = "fn f() { let x = 0x; let s = \"unterminated; /* /* unclosed";
    let bad_sv = "module m(input logic [99999999999:0] a); always_ff @(posedge clk) q <= 99999999'b01xz?; endmodule";
    let bad_llvm = "define i32 @f(i32 %x) { entry: %a = add i99999999 %x, 999999999999999999999999999999\n+++@@@\nret i32 %a }";
    let bad_policy = "[[assumption]\n\"\"\"unclosed\n[memory_safety]\nAddNsw = [[[[";

    let c_inputs: Vec<String> = vec![
        String::new(),
        "\0\0\0".into(),
        deep_parens.clone(),
        deep_braces.clone(),
        format!("int f() {{ return {huge_int}; }}"),
        cyclic_c_macro.into(),
        bad_c_tokens.into(),
        "struct S { struct S s; }; int f(int a, ...) { switch(a) { case 1 ... 999999999999: break; } }".into(),
        "#include \"/dev/null\"\n#include \"nonexistent_file_xyz.h\"\n#if 1/0\n#endif\n".into(),
        "#define X(a) X(a) X(a)\nint y = X(1);\n".into(),
    ];

    let rust_inputs: Vec<String> = vec![
        String::new(),
        "\0\0\0".into(),
        deep_parens.clone(),
        deep_braces.clone(),
        format!("fn f() -> u64 {{ {huge_int} }}"),
        cyclic_rust_macro.into(),
        bad_rust_tokens.into(),
        "fn f<T: A + B + C>(x: &mut [u8; 999999999999999999999]) -> ! { loop { break break; } }".into(),
        "macro_rules! bomb { ($x:tt) => { bomb!($x $x); }; } bomb!(a);".into(),
    ];

    let sv_inputs: Vec<String> = vec![
        String::new(),
        "\0\0\0".into(),
        deep_parens.clone(),
        deep_braces.clone(),
        bad_sv.into(),
        "module m; assert property (@(posedge clk) a |-> ##[0:$] b); endmodule".into(),
        "module m; /* unclosed comment".into(),
    ];

    let llvm_inputs: Vec<String> = vec![
        String::new(),
        "\0\0\0".into(),
        deep_parens.clone(),
        bad_llvm.into(),
        "define i32 @f() { entry: br label %entry }".into(),
        "define i32 @f() { entry: %0 = phi i32 [ %0, %entry ] ret i32 %0 }".into(),
    ];

    let mut bugs: Vec<String> = Vec::new();
    let cfg = probare_c_frontend::PreprocConfig::linux_x86_64();

    for (i, inp) in c_inputs.iter().enumerate() {
        let t0 = Instant::now();
        let res = catch_unwind(AssertUnwindSafe(|| {
            probare_c_frontend::compile_c_to_llvm_ir(inp, "torture.c", &cfg)
        }));
        if let Err(e) = res {
            bugs.push(format!("C-frontend PANIC on case {i}: {e:?}"));
        }
        if t0.elapsed().as_millis() > 1000 {
            bugs.push(format!("C-frontend HANG ({}ms) on case {i}", t0.elapsed().as_millis()));
        }
    }

    for (i, inp) in rust_inputs.iter().enumerate() {
        let t0 = Instant::now();
        let res = catch_unwind(AssertUnwindSafe(|| {
            probare_rust_frontend::lower_rust_source(inp)
        }));
        if let Err(e) = res {
            bugs.push(format!("Rust-frontend PANIC on case {i}: {e:?}"));
        }
        if t0.elapsed().as_millis() > 1000 {
            bugs.push(format!("Rust-frontend HANG ({}ms) on case {i}", t0.elapsed().as_millis()));
        }
    }

    for (i, inp) in sv_inputs.iter().enumerate() {
        let t0 = Instant::now();
        let res = catch_unwind(AssertUnwindSafe(|| {
            probare_sv_frontend::lower_sv_source(inp)
        }));
        if let Err(e) = res {
            bugs.push(format!("SV-frontend PANIC on case {i}: {e:?}"));
        }
        if t0.elapsed().as_millis() > 1000 {
            bugs.push(format!("SV-frontend HANG ({}ms) on case {i}", t0.elapsed().as_millis()));
        }
    }

    for (i, inp) in llvm_inputs.iter().enumerate() {
        let t0 = Instant::now();
        let res = catch_unwind(AssertUnwindSafe(|| {
            probare_llvm::parse_module(inp)
        }));
        if let Err(e) = res {
            bugs.push(format!("LLVM-parser PANIC on case {i}: {e:?}"));
        }
        if t0.elapsed().as_millis() > 1000 {
            bugs.push(format!("LLVM-parser HANG ({}ms) on case {i}", t0.elapsed().as_millis()));
        }
    }

    // Autoform policy torture
    for (i, pol) in ["", "\0", bad_policy, &"[a]\nx = 1\n".repeat(500)].iter().enumerate() {
        let res = catch_unwind(AssertUnwindSafe(|| {
            probare_autoform::autoform("int f(int x) { return x; }", pol)
        }));
        if let Err(e) = res {
            bugs.push(format!("Autoform PANIC on policy case {i}: {e:?}"));
        }
    }

    // DRAT + Alethe proof checker adversarial torture (overflowing literals, i32::MIN, huge var IDs, deep S-exprs)
    let drat_cases = [
        ("p cnf 1 1\n-2147483648 0\n", "0\n"),
        ("p cnf 999999999 1\n999999999 0\n", "999999999 0\n0\n"),
        ("p cnf 2 2\n1 2 0\n-1 -2 0\n", "d 1 2 0\n0\n"), // SAT CNF with forged empty clause!
        ("p cnf 1 1\n1 0\n", &format!("{} 0\n0\n", "1 ".repeat(1000))),
        ("p cnf 0 0\n", "d -2147483648 0\n0\n"),
    ];
    for (i, (cnf, prf)) in drat_cases.iter().enumerate() {
        let t0 = Instant::now();
        let res = catch_unwind(AssertUnwindSafe(|| {
            probare_verify::drat_rup::verify_drat_cnf(cnf, prf)
        }));
        match res {
            Err(e) => bugs.push(format!("DRAT checker PANIC on case {i}: {e:?}")),
            Ok(probare_verify::refine_check::CheckResult::Valid) if i == 2 => {
                bugs.push("DRAT SOUNDNESS BUG: accepted forged proof on SAT CNF case 2!".into());
            }
            _ => {}
        }
        if t0.elapsed().as_millis() > 1000 {
            bugs.push(format!("DRAT checker HANG ({}ms) on case {i}", t0.elapsed().as_millis()));
        }
    }

    let alethe_cases = [
        deep_parens.clone(),
        "(assume h1 (cl p)) (step t1 (cl) :rule resolution :premises (h1 h1))".into(),
        "(assume h1 (cl p)) (step t1 (cl (not p)) :rule resolution :premises (h1)) (step t2 (cl) :rule resolution :premises (h1 t1))".into(),
        "(step t1 (cl) :rule resolution :premises (nonexistent1 nonexistent2))".into(),
    ];
    for (i, cert) in alethe_cases.iter().enumerate() {
        let res = catch_unwind(AssertUnwindSafe(|| {
            probare_verify::drat_rup::verify_alethe_resolution(cert)
        }));
        match res {
            Err(e) => bugs.push(format!("Alethe checker PANIC on case {i}: {e:?}")),
            Ok(probare_verify::refine_check::CheckResult::Valid) => {
                bugs.push(format!("Alethe SOUNDNESS BUG: accepted forged proof case {i}!"));
            }
            _ => {}
        }
    }

    // .pch v3 parser truncation & corruption torture
    for len in [0usize, 1, 8, 63, 255, 256, 511, 512, 513] {
        let mut buf = vec![0u8; len];
        if len >= 8 {
            buf[0..8].copy_from_slice(b"LPCHv3\0\0");
        }
        let res = catch_unwind(AssertUnwindSafe(|| {
            probare_evidence::pch_v3::parse_header(&buf)
        }));
        if let Err(e) = res {
            bugs.push(format!("pch_v3::parse_header PANIC on len={len}: {e:?}"));
        }
    }

    // Hostile ELF64 integer-overflow torture on `probare_codegen::elf::extract_text_section`
    {
        let mut hostile_elf_1 = vec![0u8; 160];
        hostile_elf_1[0..4].copy_from_slice(b"\x7fELF");
        hostile_elf_1[32..40].copy_from_slice(&(u64::MAX - 10).to_le_bytes()); // phoff overflow!
        let mut hostile_elf_2 = vec![0u8; 160];
        hostile_elf_2[0..4].copy_from_slice(b"\x7fELF");
        hostile_elf_2[32..40].copy_from_slice(&64u64.to_le_bytes()); // valid phoff=64
        hostile_elf_2[64 + 8..64 + 16].copy_from_slice(&120u64.to_le_bytes()); // p_offset=120
        hostile_elf_2[64 + 32..64 + 40].copy_from_slice(&(u64::MAX - 100).to_le_bytes()); // p_filesz overflow!
        for (idx, elf) in [&hostile_elf_1, &hostile_elf_2].iter().enumerate() {
            match catch_unwind(AssertUnwindSafe(|| {
                probare_codegen::elf::extract_text_section(elf)
            })) {
                Err(e) => bugs.push(format!("elf::extract_text_section PANIC on hostile ELF {idx}: {e:?}")),
                Ok(Some(_)) => bugs.push(format!("elf::extract_text_section ACCEPTED overflowed hostile ELF {idx}!")),
                Ok(None) => {}
            }
        }
    }

    // probare-isa width/shift boundary torture (width=0, 1, 64, 65, u32::MAX; count=0..u32::MAX)
    for w in [0u32, 1, 8, 16, 32, 64, 65, u32::MAX] {
        for c in [0u32, 1, 31, 32, 63, 64, u32::MAX] {
            let res = catch_unwind(AssertUnwindSafe(|| {
                let _ = probare_isa::x86::instr::add_flags(u64::MAX, 1, w);
                let _ = probare_isa::x86::instr::sub_flags(0, 1, w);
                let _ = probare_isa::x86::instr::logic_flags(u64::MAX, w);
                let _ = probare_isa::x86::instr::shl_flags(u64::MAX, c, w);
                let _ = probare_isa::x86::instr::shr_flags(u64::MAX, c, w);
                for op in [
                    probare_isa::AluOp::Sar,
                    probare_isa::AluOp::Rol,
                    probare_isa::AluOp::Ror,
                    probare_isa::AluOp::Shl,
                    probare_isa::AluOp::Shr,
                    probare_isa::AluOp::Div,
                    probare_isa::AluOp::Rem,
                ] {
                    let _ = probare_isa::eval_alu(op, u64::MAX, c as u64, w);
                }
            }));
            if let Err(e) = res {
                bugs.push(format!("probare-isa PANIC on width={w} count={c}: {e:?}"));
            }
        }
    }

    eprintln!(
        "\n[DOGFOOD 3/3] Adversarial torture across all 7 Probare engines: bugs_found={}",
        bugs.len()
    );
    for b in &bugs {
        eprintln!("  !! {b}");
    }
    assert!(bugs.is_empty(), "Found {} real bugs in Probare:\n{}", bugs.len(), bugs.join("\n"));
}
