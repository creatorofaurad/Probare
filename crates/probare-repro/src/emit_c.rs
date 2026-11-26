//! Standalone C crash reproducer (`repro_<fn>.c`) and launcher script (`run_repro.sh`) emitter.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::heap_synth::{AllocBackend, HeapPlan};
use crate::model_extract::{ConcreteModel, ConcreteVal, ObligationKind, ParamSpec, ReproError};

/// Target C source specification passed to [`emit_c_reproducer`].
#[derive(Clone, Debug)]
pub struct CTargetSpec {
    /// Target function name inside the C source (e.g. `"main"` or `"handle_hcall"`).
    pub func_name: String,
    /// Violated obligation canonical label.
    pub obligation_label: String,
    /// Violated obligation classification.
    pub obligation_kind: ObligationKind,
    /// Path to the target C source file (included directly by `repro_<fn>.c`).
    pub source_path: PathBuf,
    /// Optional inline C source snapshot used to detect whether the file defines `main(...)`.
    pub source_contents: Option<String>,
    /// Extra header paths to `#include` before the target source.
    pub extra_headers: Vec<String>,
    /// Preprocessor `-I` include directories to forward to `clang` and `run_repro.sh`.
    pub include_dirs: Vec<PathBuf>,
    /// Preprocessor `-D` macro definitions (`NAME` or `NAME=VALUE`) to forward.
    pub defines: Vec<String>,
    /// Ordered function parameter specifications.
    pub params: Vec<ParamSpec>,
    /// Whether the target function returns `void`.
    pub returns_void: bool,
}

/// Artifacts emitted by [`emit_c_reproducer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmittedCRepro {
    /// Path to the written `repro_<fn>.c` file.
    pub repro_c_path: PathBuf,
    /// Path to the executable `run_repro.sh` launcher.
    pub run_sh_path: PathBuf,
    /// Complete C source text written to `repro_c_path`.
    pub c_source: String,
    /// Complete bash script text written to `run_sh_path`.
    pub run_script: String,
}

/// Sanitizes an arbitrary function identifier for safe filenames (`repro_<sanitized>.c`).
pub fn sanitize_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "target".to_string()
    } else {
        out
    }
}

/// Detects whether C source code defines a `main` function so the reproducer harness
/// can safely rename it via `#define main probare_target_main` around `#include`.
pub fn source_defines_main(source: &str) -> bool {
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
            continue;
        }
        if let Some(pos) = trimmed.find("main") {
            let before_ok = pos == 0
                || !trimmed.as_bytes()[pos - 1].is_ascii_alphanumeric()
                    && trimmed.as_bytes()[pos - 1] != b'_';
            let after = &trimmed[pos + 4..].trim_start();
            if before_ok && after.starts_with('(') {
                return true;
            }
        }
    }
    false
}

/// Formats a signed integer literal cleanly in C without triggering `-Woverflow` on `INT_MIN`/`INT64_MIN`.
fn format_c_signed(bits: u32, value: i128) -> String {
    if bits <= 32 {
        let v32 = value as i32;
        if v32 == i32::MIN {
            "(-2147483647 - 1)".to_string()
        } else {
            format!("{v32}")
        }
    } else {
        let v64 = value as i64;
        if v64 == i64::MIN {
            "(-9223372036854775807LL - 1LL)".to_string()
        } else {
            format!("{v64}LL")
        }
    }
}

/// Formats an unsigned integer literal cleanly in C.
fn format_c_unsigned(bits: u32, value: u128) -> String {
    if bits <= 32 {
        format!("{}U", (value & 0xffff_ffff) as u32)
    } else {
        format!("{}ULL", (value & u128::from(u64::MAX)) as u64)
    }
}

/// Renders the standalone C reproducer source string deterministically.
pub fn render_c_reproducer(
    target: &CTargetSpec,
    model: &ConcreteModel,
    heap: &HeapPlan,
) -> Result<String, ReproError> {
    let source_text = match &target.source_contents {
        Some(s) => s.clone(),
        None => fs::read_to_string(&target.source_path).map_err(|e| {
            ReproError::Io(format!(
                "failed to read target C source '{}': {e}",
                target.source_path.display()
            ))
        })?,
    };

    let defines_main = source_defines_main(&source_text);
    let target_is_main = target.func_name == "main";
    let invoked_fn = if target_is_main {
        "probare_target_main"
    } else {
        target.func_name.as_str()
    };

    let abs_source = fs::canonicalize(&target.source_path)
        .unwrap_or_else(|_| target.source_path.clone());
    let abs_source_str = abs_source.to_string_lossy().replace('\\', "/");

    let mut c = String::with_capacity(2048);
    c.push_str("/*\n");
    c.push_str(" * Probare Auto-Synthesized Standalone C Crash Reproducer\n");
    c.push_str(&format!(" * Target Function : {}\n", target.func_name));
    c.push_str(&format!(" * Target Source   : {abs_source_str}\n"));
    c.push_str(&format!(" * Obligation      : {}\n", target.obligation_label));
    c.push_str(&format!(
        " * Kind            : {}\n",
        target.obligation_kind.as_str()
    ));
    c.push_str(" */\n\n");

    c.push_str("#include <assert.h>\n");
    c.push_str("#include <stdbool.h>\n");
    c.push_str("#include <stdint.h>\n");
    c.push_str("#include <stdio.h>\n");
    c.push_str("#include <stdlib.h>\n");
    c.push_str("#include <string.h>\n");
    for hdr in &target.extra_headers {
        c.push_str(&format!("#include \"{hdr}\"\n"));
    }
    c.push('\n');

    if defines_main {
        c.push_str("#define main probare_target_main\n");
        c.push_str(&format!("#include \"{abs_source_str}\"\n"));
        c.push_str("#undef main\n\n");
    } else {
        c.push_str(&format!("#include \"{abs_source_str}\"\n\n"));
    }

    c.push_str("int main(void) {\n");
    c.push_str(&heap.render_setup_c(AllocBackend::Userspace, "    "));

    // Materialize typed function arguments in deterministic positional order.
    let mut param_map: BTreeMap<usize, &ParamSpec> = BTreeMap::new();
    for p in &target.params {
        param_map.insert(p.index, p);
    }

    let mut call_args = Vec::with_capacity(param_map.len());
    for (idx, param) in &param_map {
        let Some(val) = model.args.get(idx) else {
            return Err(ReproError::IncompleteModel {
                missing: vec![param.smt_var.clone()],
            });
        };
        let arg_var = format!("arg_{}_{}", idx, sanitize_ident(&param.name));
        match val {
            ConcreteVal::Int { bits, value } => {
                c.push_str(&format!(
                    "    {} {arg_var} = {};\n",
                    param.c_type,
                    format_c_signed(*bits, *value)
                ));
            }
            ConcreteVal::UInt { bits, value } => {
                c.push_str(&format!(
                    "    {} {arg_var} = {};\n",
                    param.c_type,
                    format_c_unsigned(*bits, *value)
                ));
            }
            ConcreteVal::Bool(b) => {
                let lit = if *b { "true" } else { "false" };
                c.push_str(&format!("    {} {arg_var} = {lit};\n", param.c_type));
            }
            ConcreteVal::Ptr { raw_addr, target } => {
                let expr = heap.rewrite_pointer_c(*raw_addr, *target, &param.c_type);
                c.push_str(&format!("    {} {arg_var} = {expr};\n", param.c_type));
            }
            ConcreteVal::Struct { name, bytes, .. } => {
                c.push_str(&format!("    {name} {arg_var};\n"));
                c.push_str(&format!("    memset(&{arg_var}, 0, sizeof({arg_var}));\n"));
                if !bytes.is_empty() {
                    c.push_str(&format!(
                        "    uint8_t *{arg_var}_raw = (uint8_t *)&{arg_var};\n"
                    ));
                    for (&off, &b) in bytes {
                        c.push_str(&format!(
                            "    if ({off}ULL < sizeof({arg_var})) {{ {arg_var}_raw[{off}ULL] = 0x{b:02x}U; }}\n"
                        ));
                    }
                }
            }
            ConcreteVal::Array { elems } => {
                let elem_c = match &param.ty {
                    crate::model_extract::ParamType::Array { elem, .. } => elem.default_c_type(),
                    _ => "int".to_string(),
                };
                let mut elem_lits = Vec::with_capacity(elems.len());
                for e in elems {
                    match e {
                        ConcreteVal::Int { bits, value } => {
                            elem_lits.push(format_c_signed(*bits, *value))
                        }
                        ConcreteVal::UInt { bits, value } => {
                            elem_lits.push(format_c_unsigned(*bits, *value))
                        }
                        ConcreteVal::Bool(b) => {
                            elem_lits.push(if *b { "true" } else { "false" }.to_string())
                        }
                        ConcreteVal::Ptr { raw_addr, target } => {
                            elem_lits.push(heap.rewrite_pointer_c(*raw_addr, *target, "void *"))
                        }
                        _ => elem_lits.push("0".to_string()),
                    }
                }
                let body = if elem_lits.is_empty() {
                    "0".to_string()
                } else {
                    elem_lits.join(", ")
                };
                c.push_str(&format!("    {elem_c} {arg_var}[] = {{ {body} }};\n"));
            }
        }
        call_args.push(arg_var);
    }

    // Special case: if target is `main(int argc, char *argv[])` with 0 modeled params,
    // detect whether original main takes `(int argc, char *argv[])` and pass dummy argv.
    if target_is_main && call_args.is_empty() && main_takes_argc_argv(&source_text) {
        c.push_str("    char *probare_argv[] = { (char *)\"repro\", NULL };\n");
        c.push_str("    (void)probare_target_main(1, probare_argv);\n");
    } else if target.returns_void {
        c.push_str(&format!("    {invoked_fn}({});\n", call_args.join(", ")));
    } else {
        c.push_str(&format!(
            "    (void){invoked_fn}({});\n",
            call_args.join(", ")
        ));
    }

    c.push_str(&heap.render_cleanup_c(AllocBackend::Userspace, "    "));
    c.push_str("    return 0;\n");
    c.push_str("}\n");

    Ok(c)
}

fn main_takes_argc_argv(source: &str) -> bool {
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(pos) = trimmed.find("main") {
            let after = trimmed[pos + 4..].trim_start();
            if let Some(open) = after.strip_prefix('(') {
                if let Some(close_idx) = open.find(')') {
                    let params = open[..close_idx].trim();
                    if params.contains("argc") || params.contains("argv") {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Renders the standalone executable `run_repro.sh` launcher script.
pub fn render_run_sh(target: &CTargetSpec, repro_filename: &str) -> String {
    let mut flags: Vec<String> = vec![
        "-O0".to_string(),
        "-g".to_string(),
        "-fno-omit-frame-pointer".to_string(),
        "-fsanitize=address,undefined".to_string(),
        "-fno-sanitize-recover=all".to_string(),
    ];
    if target.obligation_kind.is_unsigned_overflow() {
        flags.push("-fsanitize=unsigned-integer-overflow".to_string());
    }
    for inc in &target.include_dirs {
        flags.push(format!("-I\"{}\"", inc.to_string_lossy()));
    }
    for def in &target.defines {
        flags.push(format!("-D\"{def}\""));
    }

    format!(
        "#!/usr/bin/env bash\n\
set -euo pipefail\n\
DIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\n\
clang {flags_str} \"$DIR/{repro_filename}\" -lm -o \"$DIR/repro.bin\"\n\
ASAN_OPTIONS=detect_leaks=0:halt_on_error=1 \\\n\
UBSAN_OPTIONS=print_stacktrace=1:halt_on_error=1 \\\n\
\"$DIR/repro.bin\"\n",
        flags_str = flags.join(" "),
    )
}

/// Writes `repro_<fn>.c` and executable `run_repro.sh` into `out_dir`.
pub fn emit_c_reproducer(
    target: &CTargetSpec,
    model: &ConcreteModel,
    heap: &HeapPlan,
    out_dir: &Path,
) -> Result<EmittedCRepro, ReproError> {
    fs::create_dir_all(out_dir)
        .map_err(|e| ReproError::Io(format!("failed to create '{}': {e}", out_dir.display())))?;

    let safe_fn = sanitize_ident(&target.func_name);
    let repro_filename = format!("repro_{safe_fn}.c");
    let repro_c_path = out_dir.join(&repro_filename);
    let run_sh_path = out_dir.join("run_repro.sh");

    let c_source = render_c_reproducer(target, model, heap)?;
    let run_script = render_run_sh(target, &repro_filename);

    fs::write(&repro_c_path, &c_source).map_err(|e| {
        ReproError::Io(format!(
            "failed to write '{}': {e}",
            repro_c_path.display()
        ))
    })?;
    fs::write(&run_sh_path, &run_script).map_err(|e| {
        ReproError::Io(format!(
            "failed to write '{}': {e}",
            run_sh_path.display()
        ))
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&run_sh_path)
            .map_err(|e| ReproError::Io(format!("stat '{}': {e}", run_sh_path.display())))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&run_sh_path, perms)
            .map_err(|e| ReproError::Io(format!("chmod '{}': {e}", run_sh_path.display())))?;
    }

    Ok(EmittedCRepro {
        repro_c_path,
        run_sh_path,
        c_source,
        run_script,
    })
}
