//! Standalone Rust crash reproducer (`repro_<fn>.rs`) emitter for Rust verification targets.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::emit_c::sanitize_ident;
use crate::heap_synth::HeapPlan;
use crate::model_extract::{ConcreteModel, ConcreteVal, ObligationKind, ParamSpec, ReproError};

/// Whether the emitted Rust reproducer is a `#[test]` function or an executable `fn main()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RustEmitMode {
    /// Emit `fn main()`.
    Main,
    /// Emit `#[test] fn repro_<fn>()`.
    Test,
}

/// Target Rust source specification passed to [`emit_rust_reproducer`].
#[derive(Clone, Debug)]
pub struct RustTargetSpec {
    /// Target Rust function name or path (e.g. `"parse_packet"` or `"target::parse_packet"`).
    pub func_name: String,
    /// Violated obligation canonical label.
    pub obligation_label: String,
    /// Violated obligation classification.
    pub obligation_kind: ObligationKind,
    /// Optional inline Rust target source embedded directly into the standalone reproducer.
    pub inline_source: Option<String>,
    /// Optional module import line (e.g. `"use my_crate::parse_packet;"`).
    pub use_import: Option<String>,
    /// Ordered function parameter specifications.
    pub params: Vec<ParamSpec>,
    /// Whether to emit `fn main()` or `#[test]`.
    pub mode: RustEmitMode,
}

/// Artifacts emitted by [`emit_rust_reproducer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmittedRustRepro {
    /// Path to the written `repro_<fn>.rs` file.
    pub repro_rs_path: PathBuf,
    /// Complete Rust source text written to `repro_rs_path`.
    pub rust_source: String,
}

/// Renders a deterministic standalone Rust reproducer source string.
pub fn render_rust_reproducer(
    target: &RustTargetSpec,
    model: &ConcreteModel,
    heap: &HeapPlan,
) -> Result<String, ReproError> {
    let mut rs = String::with_capacity(1024);
    rs.push_str("// Probare Auto-Synthesized Standalone Rust Reproducer\n");
    rs.push_str(&format!("// Target Function : {}\n", target.func_name));
    rs.push_str(&format!("// Obligation      : {}\n", target.obligation_label));
    rs.push_str(&format!(
        "// Kind            : {}\n\n",
        target.obligation_kind.as_str()
    ));

    if let Some(ref import_line) = target.use_import {
        rs.push_str(import_line);
        if !import_line.ends_with('\n') {
            rs.push('\n');
        }
        rs.push('\n');
    }

    if let Some(ref inline_src) = target.inline_source {
        rs.push_str(inline_src);
        if !inline_src.ends_with('\n') {
            rs.push('\n');
        }
        rs.push('\n');
    }

    let safe_fn = sanitize_ident(&target.func_name);
    match target.mode {
        RustEmitMode::Main => rs.push_str("fn main() {\n"),
        RustEmitMode::Test => {
            rs.push_str("#[test]\n");
            rs.push_str(&format!("fn repro_{safe_fn}() {{\n"));
        }
    }

    // Materialize backing buffers for any symbolic memory objects deterministically.
    for obj in heap.objects.values() {
        rs.push_str(&format!(
            "    let mut {}_buf: Vec<u8> = vec![0u8; {}];\n",
            obj.var_name, obj.size
        ));
        for (&off, &byte) in &obj.init_bytes {
            if off < obj.size {
                rs.push_str(&format!(
                    "    {}_buf[{off}] = 0x{byte:02x};\n",
                    obj.var_name
                ));
            }
        }
    }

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
        let rty = &param.rust_type;
        match val {
            ConcreteVal::Int { value, .. } => {
                rs.push_str(&format!("    let {arg_var}: {rty} = {value}_{rty};\n"));
            }
            ConcreteVal::UInt { value, .. } => {
                rs.push_str(&format!("    let {arg_var}: {rty} = {value}_{rty};\n"));
            }
            ConcreteVal::Bool(b) => {
                rs.push_str(&format!("    let {arg_var}: bool = {b};\n"));
            }
            ConcreteVal::Ptr { raw_addr, target } => {
                if *raw_addr == 0 {
                    rs.push_str(&format!(
                        "    let {arg_var}: {rty} = core::ptr::null_mut();\n"
                    ));
                } else if let Some((id, offset)) = target {
                    if let Some(obj) = heap.objects.get(id) {
                        if *offset == 0 {
                            rs.push_str(&format!(
                                "    let {arg_var}: {rty} = {}_buf.as_mut_ptr() as {rty};\n",
                                obj.var_name
                            ));
                        } else {
                            rs.push_str(&format!(
                                "    let {arg_var}: {rty} = {}_buf.as_mut_ptr().wrapping_add({offset}) as {rty};\n",
                                obj.var_name
                            ));
                        }
                    } else {
                        rs.push_str(&format!(
                            "    let {arg_var}: {rty} = 0x{raw_addr:x}usize as {rty};\n"
                        ));
                    }
                } else {
                    rs.push_str(&format!(
                        "    let {arg_var}: {rty} = 0x{raw_addr:x}usize as {rty};\n"
                    ));
                }
            }
            ConcreteVal::Struct { name, fields, .. } => {
                let mut f_inits = Vec::with_capacity(fields.len());
                for (fname, fval) in fields {
                    let expr = format_rust_scalar(fval);
                    f_inits.push(format!("{fname}: {expr}"));
                }
                rs.push_str(&format!(
                    "    let {arg_var} = {name} {{ {} }};\n",
                    f_inits.join(", ")
                ));
            }
            ConcreteVal::Array { elems } => {
                let elem_exprs: Vec<String> = elems.iter().map(format_rust_scalar).collect();
                rs.push_str(&format!(
                    "    let {arg_var}: {rty} = [{}];\n",
                    elem_exprs.join(", ")
                ));
            }
        }
        call_args.push(arg_var);
    }

    rs.push_str(&format!(
        "    let _ = {}({});\n",
        target.func_name,
        call_args.join(", ")
    ));
    rs.push_str("}\n");
    Ok(rs)
}

fn format_rust_scalar(val: &ConcreteVal) -> String {
    match val {
        ConcreteVal::Int { value, .. } => format!("{value}"),
        ConcreteVal::UInt { value, .. } => format!("{value}"),
        ConcreteVal::Bool(b) => format!("{b}"),
        ConcreteVal::Ptr { raw_addr: 0, .. } => "core::ptr::null_mut()".to_string(),
        ConcreteVal::Ptr { raw_addr, .. } => format!("0x{raw_addr:x}usize as *mut _"),
        _ => "Default::default()".to_string(),
    }
}

/// Writes `repro_<fn>.rs` into `out_dir`.
pub fn emit_rust_reproducer(
    target: &RustTargetSpec,
    model: &ConcreteModel,
    heap: &HeapPlan,
    out_dir: &Path,
) -> Result<EmittedRustRepro, ReproError> {
    fs::create_dir_all(out_dir)
        .map_err(|e| ReproError::Io(format!("failed to create '{}': {e}", out_dir.display())))?;

    let safe_fn = sanitize_ident(&target.func_name);
    let repro_rs_path = out_dir.join(format!("repro_{safe_fn}.rs"));
    let rust_source = render_rust_reproducer(target, model, heap)?;
    fs::write(&repro_rs_path, &rust_source).map_err(|e| {
        ReproError::Io(format!(
            "failed to write '{}': {e}",
            repro_rs_path.display()
        ))
    })?;

    Ok(EmittedRustRepro {
        repro_rs_path,
        rust_source,
    })
}
