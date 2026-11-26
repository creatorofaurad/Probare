//! Automatic C fuzz/sanitizer harness generator from textual LLVM SSA IR (`.ll`).
//!
//! Extracts the target function's parameter signature and module-level globals
//! from `.ll` IR and emits a self-contained C11 harness suitable for AFL++ or
//! standalone sanitizer replay (`probare-fuzz audit`).

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use probare_llvm::ir::Type;
use probare_llvm::{parse_module, parse_module_lenient};

/// Specification of a single subsystem operation in an [`OpsTable`].
#[derive(Debug, Clone)]
pub struct OpSpec {
    /// Operation name (e.g., `"open"`, `"read"`, `"ioctl"`).
    pub name: String,
    /// C statement template invoked at this dispatch arm.
    pub call_template: String,
}

/// Subsystem operations table (`file_operations`, `net_device_ops`, driver vtable)
/// used by [`generate_ops_harness`] to emit `K_seq`-step symbolic driver sequences.
#[derive(Debug, Clone)]
pub struct OpsTable {
    /// C struct or subsystem name.
    pub struct_name: String,
    /// Ordered list of callable operations.
    pub operations: Vec<OpSpec>,
}

/// Generates a `K_seq`-step symbolic multi-operation driver harness for `ops_struct`,
/// writing the C source to `output_path` and returning the generated C text.
pub fn generate_ops_harness(
    ops_struct: &OpsTable,
    k_seq: u32,
    output_path: &Path,
) -> Result<String> {
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut harness = String::with_capacity(2048);
    let _ = writeln!(
        harness,
        "/* Auto-generated {k_seq}-step OpsTable harness for {} */",
        ops_struct.struct_name
    );
    harness.push_str("#include <stddef.h>\n#include <stdint.h>\n#include <string.h>\n\n");
    harness.push_str("int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {\n");
    harness.push_str("    if (!data || size < 2U) { return 0; }\n\n");
    harness.push_str("    int ops[16] = {0};\n");
    harness.push_str("    for (size_t i = 0U; i < 16U && i * 2U < size; i++) {\n");
    harness.push_str("        ops[i] = (int)data[i * 2U];\n");
    harness.push_str("    }\n\n");
    harness.push_str("    int fd = -1;\n");
    harness.push_str("    void *ptr = NULL;\n");
    harness.push_str("    uint64_t arg = 0ULL;\n");
    harness.push_str("    (void)fd; (void)ptr; (void)arg;\n\n");

    let n_ops = ops_struct.operations.len().max(1);
    for step in 0..k_seq {
        let _ = writeln!(harness, "    /* Step {step} */");
        let _ = writeln!(harness, "    if ((size_t)({step}U * 2U + 1U) < size) {{");
        let _ = writeln!(harness, "        arg = (uint64_t)data[{step}U * 2U + 1U];");
        let _ = writeln!(
            harness,
            "        switch ((unsigned int)ops[{step}U % 16U] % {n_ops}U) {{"
        );
        for (idx, op) in ops_struct.operations.iter().enumerate() {
            let _ = writeln!(harness, "            case {idx}U: /* {} */", op.name);
            let _ = writeln!(harness, "                {};", op.call_template);
            harness.push_str("                break;\n");
        }
        harness.push_str("            default:\n                break;\n        }\n    }\n\n");
    }

    harness.push_str("    return 0;\n}\n");
    fs::write(output_path, &harness)
        .with_context(|| format!("failed writing ops harness '{}'", output_path.display()))?;
    Ok(harness)
}

/// Metadata describing an auto-generated C harness file.
#[derive(Debug, Clone)]
pub struct GeneratedHarness {
    /// Path to the generated `.c` harness source file.
    pub harness_c_path: PathBuf,
    /// Target function name invoked by the harness.
    pub func_name: String,
    /// Configured fuzzer backing buffer size per pointer/global in bytes.
    pub input_size: usize,
}

fn llvm_type_to_c(ty: &Type) -> &'static str {
    match ty {
        Type::Void => "void",
        Type::Int(1) => "_Bool",
        Type::Int(8) => "uint8_t",
        Type::Int(16) => "uint16_t",
        Type::Int(32) => "uint32_t",
        Type::Int(64) => "uint64_t",
        Type::Int(_) => "uint64_t",
        Type::Float(32) => "float",
        Type::Float(_) => "double",
        Type::Ptr
        | Type::Array(_, _)
        | Type::Vector(_, _)
        | Type::Struct(_)
        | Type::Label
        | Type::Metadata
        | Type::Other(_) => "void *",
    }
}

fn llvm_type_byte_width(ty: &Type) -> usize {
    match ty {
        Type::Void => 0,
        Type::Int(bits) => (*bits as usize).div_ceil(8).max(1),
        Type::Float(32) => 4,
        Type::Float(_)
        | Type::Ptr
        | Type::Array(_, _)
        | Type::Vector(_, _)
        | Type::Struct(_)
        | Type::Label
        | Type::Metadata
        | Type::Other(_) => 8,
    }
}

fn extract_global_names(ir_text: &str) -> Vec<String> {
    let mut globals = Vec::new();
    for line in ir_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('@') {
            if let Some(eq_pos) = rest.find('=') {
                let name = rest[..eq_pos].trim();
                let rhs = &rest[eq_pos + 1..];
                if !name.is_empty()
                    && !name.starts_with('.')
                    && !name.starts_with("llvm.")
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && rhs.contains("global")
                    && !rhs.contains("internal")
                    && !rhs.contains("private")
                {
                    globals.push(name.to_string());
                }
            }
        }
    }
    globals
}

fn extract_external_decls(ir_text: &str) -> Vec<(String, String, String)> {
    const LIBC_SKIP: &[&str] = &[
        "printf",
        "fprintf",
        "snprintf",
        "fopen",
        "fread",
        "fclose",
        "fflush",
        "malloc",
        "calloc",
        "realloc",
        "free",
        "aligned_alloc",
        "memcpy",
        "memset",
        "memmove",
        "memcmp",
        "strlen",
        "strcmp",
        "strncmp",
        "abort",
        "exit",
        "_Exit",
        "setrlimit",
    ];
    let mut stubs = Vec::new();
    for line in ir_text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("declare ") else {
            continue;
        };
        let Some(at_pos) = rest.find('@') else {
            continue;
        };
        let before_at = rest[..at_pos].trim();
        let ret_tok = before_at.split_whitespace().last().unwrap_or("void");
        let after_at = &rest[at_pos + 1..];
        let Some(lparen) = after_at.find('(') else {
            continue;
        };
        let Some(rparen) = after_at.rfind(')') else {
            continue;
        };
        let name = after_at[..lparen].trim();
        if name.is_empty()
            || name.starts_with("llvm.")
            || name.starts_with("__")
            || LIBC_SKIP.contains(&name)
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            continue;
        }
        let params_raw = after_at[lparen + 1..rparen].trim();
        if params_raw.contains("...") {
            continue;
        }
        let c_ret = match ret_tok {
            "void" => "void",
            "i1" => "_Bool",
            "i8" => "uint8_t",
            "i16" => "uint16_t",
            "i32" => "uint32_t",
            "float" => "float",
            "double" => "double",
            "ptr" => "void *",
            _ => "uint64_t",
        };
        let c_params = if params_raw.is_empty() {
            "void".to_string()
        } else {
            let mut ps = Vec::new();
            for (idx, part) in params_raw.split(',').enumerate() {
                let ptok = part.split_whitespace().next().unwrap_or("i64");
                let pcty = match ptok {
                    "i1" => "_Bool",
                    "i8" => "uint8_t",
                    "i16" => "uint16_t",
                    "i32" => "uint32_t",
                    "float" => "float",
                    "double" => "double",
                    "ptr" => "void *",
                    _ => "uint64_t",
                };
                ps.push(format!("{pcty} p_{idx}"));
            }
            ps.join(", ")
        };
        stubs.push((c_ret.to_string(), name.to_string(), c_params));
    }
    stubs
}

/// Generates a standalone C11 fuzz harness for `func_name` from `ll_path`,
/// writing the C source into `out_dir` (or the system temp directory if `None`).
pub fn generate_c_harness(
    ll_path: &Path,
    func_name: &str,
    input_size: usize,
    out_dir: Option<&Path>,
) -> Result<GeneratedHarness> {
    let ir_text = fs::read_to_string(ll_path)
        .with_context(|| format!("failed reading LLVM IR '{}'", ll_path.display()))?;
    let module = parse_module(&ir_text)
        .or_else(|_| parse_module_lenient(&ir_text))
        .map_err(|e| anyhow::anyhow!("failed parsing LLVM IR '{}': {e}", ll_path.display()))?;

    let func = module
        .functions
        .iter()
        .find(|f| f.name == func_name)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "function '{func_name}' not found in '{}'",
                ll_path.display()
            )
        })?;

    let buf_cap = input_size.clamp(64, 65_536);
    let ret_c = llvm_type_to_c(&func.ret_ty);

    let mut param_c_decls = Vec::new();
    for (idx, (_, pty)) in func.params.iter().enumerate() {
        param_c_decls.push(format!("{} arg_{idx}", llvm_type_to_c(pty)));
    }
    let sig_params = if param_c_decls.is_empty() {
        "void".to_string()
    } else {
        param_c_decls.join(", ")
    };

    let mut code = String::with_capacity(4096);
    let _ = writeln!(
        code,
        "/* Auto-generated Probare-Fuzz C11 Harness for {func_name}() */"
    );
    code.push_str(
        "#include <stdbool.h>\n\
         #include <stddef.h>\n\
         #include <stdint.h>\n\
         #include <stdio.h>\n\
         #include <string.h>\n\
         #include <sys/resource.h>\n\n",
    );

    for gname in extract_global_names(&ir_text) {
        let _ = writeln!(
            code,
            "extern uint8_t {gname}[]; /* modeled module global */"
        );
    }
    for (cret, cname, cparams) in extract_external_decls(&ir_text) {
        if cname != func_name {
            if cret == "void" {
                let _ = writeln!(code, "__attribute__((weak)) void {cname}({cparams}) {{}}");
            } else if cret == "void *" {
                let _ = writeln!(
                    code,
                    "__attribute__((weak)) void *{cname}({cparams}) {{ return NULL; }}"
                );
            } else {
                let _ = writeln!(
                    code,
                    "__attribute__((weak)) {cret} {cname}({cparams}) {{ return 0; }}"
                );
            }
        }
    }
    let _ = writeln!(code, "\nextern {ret_c} {func_name}({sig_params});\n");

    for (idx, (_, pty)) in func.params.iter().enumerate() {
        if matches!(pty, Type::Ptr) {
            let _ = writeln!(code, "static uint8_t g_probare_ptr_arg_{idx}[{buf_cap}];");
        }
    }

    code.push_str(
        "\nstatic uint64_t probare_read_le(const uint8_t *data, size_t size, size_t *off, size_t nbytes) {\n\
             uint64_t v = 0ULL;\n\
             for (size_t i = 0U; i < nbytes; i++) {\n\
                 uint8_t b = (*off < size) ? data[*off] : 0U;\n\
                 (*off)++;\n\
                 v |= ((uint64_t)b) << (i * 8U);\n\
             }\n\
             return v;\n\
         }\n\n\
         int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {\n\
             struct rlimit zero_core = {0U, 0U};\n\
             (void)setrlimit(RLIMIT_CORE, &zero_core);\n\
             if (!data) { return 0; }\n\
             size_t off = 0U;\n",
    );

    let mut call_args = Vec::new();
    for (idx, (_, pty)) in func.params.iter().enumerate() {
        match pty {
            Type::Ptr => {
                let slice_len = 64usize.min(buf_cap);
                let _ = writeln!(
                    code,
                    "    memset(g_probare_ptr_arg_{idx}, 0, sizeof(g_probare_ptr_arg_{idx}));\n\
                     \x20   for (size_t i = 0U; i < {slice_len}U && off < size; i++) {{\n\
                     \x20       g_probare_ptr_arg_{idx}[i] = data[off++];\n\
                     \x20   }}"
                );
                call_args.push(format!("(void *)g_probare_ptr_arg_{idx}"));
            }
            Type::Float(32) => {
                let _ = writeln!(
                    code,
                    "    uint32_t raw_f_{idx} = (uint32_t)probare_read_le(data, size, &off, 4U);\n\
                     \x20   float val_{idx} = 0.0f;\n\
                     \x20   memcpy(&val_{idx}, &raw_f_{idx}, sizeof(float));"
                );
                call_args.push(format!("val_{idx}"));
            }
            Type::Float(_) => {
                let _ = writeln!(
                    code,
                    "    uint64_t raw_d_{idx} = probare_read_le(data, size, &off, 8U);\n\
                     \x20   double val_{idx} = 0.0;\n\
                     \x20   memcpy(&val_{idx}, &raw_d_{idx}, sizeof(double));"
                );
                call_args.push(format!("val_{idx}"));
            }
            Type::Int(1) => {
                let _ = writeln!(
                    code,
                    "    _Bool val_{idx} = (probare_read_le(data, size, &off, 1U) & 1ULL) != 0ULL;"
                );
                call_args.push(format!("val_{idx}"));
            }
            other => {
                let cty = llvm_type_to_c(other);
                let nbytes = llvm_type_byte_width(other);
                let _ = writeln!(
                    code,
                    "    {cty} val_{idx} = ({cty})probare_read_le(data, size, &off, {nbytes}U);"
                );
                call_args.push(format!("val_{idx}"));
            }
        }
    }

    let joined_args = call_args.join(", ");
    let _ = writeln!(code, "    (void){func_name}({joined_args});");
    code.push_str(
        "    return 0;\n\
         }\n\n\
         #if !defined(FUZZING_BUILD_MODE_LIBFUZZER) && !defined(NO_HARNESS_MAIN)\n\
         int main(int argc, char **argv) {\n\
             FILE *fp = stdin;\n\
             if (argc > 1) {\n\
                 fp = fopen(argv[1], \"rb\");\n\
                 if (!fp) { return 1; }\n\
             }\n\
             uint8_t buf[65536];\n\
             size_t n = fread(buf, 1U, sizeof(buf), fp);\n\
             if (fp != stdin) { fclose(fp); }\n\
             return LLVMFuzzerTestOneInput(buf, n);\n\
         }\n\
         #endif\n",
    );

    let dest_dir = match out_dir {
        Some(d) => {
            fs::create_dir_all(d)?;
            d.to_path_buf()
        }
        None => std::env::temp_dir(),
    };
    let harness_c_path = dest_dir.join(format!("probare_auto_harness_{func_name}.c"));
    fs::write(&harness_c_path, code)
        .with_context(|| format!("failed writing '{}'", harness_c_path.display()))?;

    Ok(GeneratedHarness {
        harness_c_path,
        func_name: func_name.to_string(),
        input_size: buf_cap,
    })
}

/// Compiles a C target + harness into an executable binary (using `afl-clang-fast` when
/// available, falling back cleanly to `clang`), with optional ASan + UBSan.
pub fn compile_c_harness(
    target_c: &Path,
    harness_c: &Path,
    extra_c_sources: &[PathBuf],
    include_dirs: &[PathBuf],
    asan: bool,
    out_bin: &Path,
) -> Result<PathBuf> {
    if let Some(parent) = out_bin.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let compiler = if command_in_path("afl-clang-fast") {
        "afl-clang-fast"
    } else {
        "clang"
    };

    let mut cmd = Command::new(compiler);
    cmd.args(["-O1", "-g", "-fno-omit-frame-pointer"]);
    if asan {
        cmd.args(["-fsanitize=address,undefined", "-fno-sanitize-recover=all"]);
    }
    for inc in include_dirs {
        cmd.arg(format!("-I{}", inc.display()));
    }
    if let Some(parent) = target_c.parent() {
        if !parent.as_os_str().is_empty() {
            cmd.arg(format!("-I{}", parent.display()));
        }
    }
    cmd.arg(harness_c);
    cmd.arg(target_c);
    for extra in extra_c_sources {
        cmd.arg(extra);
    }
    cmd.arg("-o").arg(out_bin);

    let out = cmd
        .output()
        .with_context(|| format!("failed to invoke {compiler} to build fuzz harness"))?;
    if !out.status.success() {
        bail!(
            "{compiler} failed compiling harness '{}':\n{}",
            out_bin.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    Ok(out_bin.to_path_buf())
}

fn command_in_path(bin: &str) -> bool {
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if dir.join(bin).is_file() {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_c_harness_from_ll() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ll_file = dir.path().join("sample.ll");
        fs::write(
            &ll_file,
            "@g_counter = global i32 0\n\
             define i32 @demo_fn(i32 %a, ptr %buf) {\n\
             entry:\n\
               %r = add i32 %a, 1\n\
               ret i32 %r\n\
             }\n",
        )?;

        let gen = generate_c_harness(&ll_file, "demo_fn", 256, Some(dir.path()))?;
        assert!(gen.harness_c_path.is_file());
        let src = fs::read_to_string(&gen.harness_c_path)?;
        assert!(src.contains("extern uint32_t demo_fn(uint32_t arg_0, void * arg_1);"));
        assert!(src.contains("g_probare_ptr_arg_1[256]"));
        assert!(src.contains("g_counter"));
        Ok(())
    }

    #[test]
    fn test_generate_ops_harness_emits_k_seq_switch() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let out_c = dir.path().join("ops_harness.c");
        let table = OpsTable {
            struct_name: "demo_file_operations".to_string(),
            operations: vec![
                OpSpec {
                    name: "open".to_string(),
                    call_template: "fd = demo_open((int)arg)".to_string(),
                },
                OpSpec {
                    name: "ioctl".to_string(),
                    call_template: "demo_ioctl(fd, arg)".to_string(),
                },
                OpSpec {
                    name: "release".to_string(),
                    call_template: "demo_close(fd)".to_string(),
                },
            ],
        };
        let src = generate_ops_harness(&table, 4, &out_c)?;
        assert!(out_c.is_file());
        assert!(src.contains("/* Step 3 */"));
        assert!(src.contains("demo_ioctl(fd, arg);"));
        Ok(())
    }
}
