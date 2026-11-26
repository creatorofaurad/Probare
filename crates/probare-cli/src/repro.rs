//! Standalone reproduction bundle generator for disclosed findings.
//! SPEC: T15.R001..T15.R009

use std::fs;
use std::path::Path;
use std::process::Command;

/// Error conditions during reproduction bundle creation.
#[derive(Debug)]
pub enum ReproError {
    /// Finding does not have confirmed native status.
    NotRefutedConfirmed(String),
    /// File system or process I/O error.
    Io(std::io::Error),
    /// Reproduction verification script failed to reproduce.
    VerificationFailed(String),
}

impl std::fmt::Display for ReproError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReproError::NotRefutedConfirmed(msg) => {
                write!(f, "finding is not REFUTED_CONFIRMED: {msg}")
            }
            ReproError::Io(e) => write!(f, "I/O error: {e}"),
            ReproError::VerificationFailed(msg) => {
                write!(f, "reproduction self-test failed: {msg}")
            }
        }
    }
}

impl std::error::Error for ReproError {}

impl From<std::io::Error> for ReproError {
    fn from(e: std::io::Error) -> Self {
        ReproError::Io(e)
    }
}

/// Parameters for generating a reproduction bundle.
pub struct ReproBundleConfig<'a> {
    /// Finding obligation label.
    pub label: &'a str,
    /// Kind of undefined behavior (e.g. AddNsw, DivZero).
    pub kind: &'a str,
    /// C source code of the function under test.
    pub source_c: &'a str,
    /// C harness calling the function with counterexample inputs.
    pub harness_c: &'a str,
    /// Expected sanitizer output string.
    pub expected_msg: &'a str,
    /// Whether the finding was confirmed natively.
    pub is_confirmed: bool,
}

/// Generates a self-contained reproduction bundle in `out_dir`.
/// SPEC: T15.R001..T15.R008
pub fn generate_repro_bundle(
    config: &ReproBundleConfig<'_>,
    out_dir: &Path,
) -> Result<(), ReproError> {
    if !config.is_confirmed {
        return Err(ReproError::NotRefutedConfirmed(config.label.to_string()));
    }

    fs::create_dir_all(out_dir)?;

    // 1. README.md
    let readme = format!(
        "# Probare Bug Reproduction: {}\n\n\
        - **Label**: {}\n\
        - **Undefined Behavior Kind**: {}\n\n\
        ## Execution\n\
        Run `./run.sh` to compile with Clang and UBSan and execute the reproducing harness.\n",
        config.label, config.label, config.kind
    );
    fs::write(out_dir.join("README.md"), readme)?;

    // 2. source.c
    fs::write(out_dir.join("source.c"), config.source_c)?;

    // 3. harness.c
    fs::write(out_dir.join("harness.c"), config.harness_c)?;

    // 4. expected.txt
    let exp_trimmed = config.expected_msg.trim();
    fs::write(out_dir.join("expected.txt"), format!("{exp_trimmed}\n"))?;

    // 5. run.sh
    let run_sh = r#"#!/usr/bin/env bash
set -euo pipefail
clang -O0 -fsanitize=undefined -fno-sanitize-recover=all -g source.c harness.c -o replay.bin
./replay.bin 2>&1 | tee output.log || true
if grep -qF -f expected.txt output.log; then
    echo "REPRODUCTION SUCCESS: expected sanitizer message matched"
    exit 0
else
    echo "REPRODUCTION FAILED: expected message not found"
    exit 1
fi
"#;
    let run_path = out_dir.join("run.sh");
    fs::write(&run_path, run_sh)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&run_path)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&run_path, perms)?;
    }

    // Self-test execution: run run.sh once before declaring success
    // SPEC: T15.R006, T15.R008
    let status = Command::new("bash")
        .arg("run.sh")
        .current_dir(out_dir)
        .status()?;

    if !status.success() {
        return Err(ReproError::VerificationFailed(format!(
            "run.sh exited with code {:?}",
            status.code()
        )));
    }

    Ok(())
}

/// Converts a `probare_driver::ModelValue` into a canonical `probare_solver::NormalizedValue`.
pub fn driver_value_to_normalized(
    val: &probare_driver::ModelValue,
) -> probare_solver::NormalizedValue {
    match val {
        probare_driver::ModelValue::BitVec { width, value } => {
            let mask = if *width >= 128 {
                u128::MAX
            } else if *width == 0 {
                0
            } else {
                (1u128 << width) - 1
            };
            probare_solver::NormalizedValue::BitVec {
                width: *width,
                value: (*value as u128) & mask,
            }
        }
        probare_driver::ModelValue::Bool(b) => probare_solver::NormalizedValue::Bool(*b),
        probare_driver::ModelValue::MapArray { default, stores } => {
            let mut norm_stores = std::collections::BTreeMap::new();
            for (&idx, elem) in stores {
                norm_stores.insert(idx, driver_value_to_normalized(elem));
            }
            probare_solver::NormalizedValue::Array {
                default: Box::new(driver_value_to_normalized(default)),
                stores: norm_stores,
            }
        }
        probare_driver::ModelValue::Array(elems) => {
            let mut norm_stores = std::collections::BTreeMap::new();
            for (idx, elem) in elems.iter().enumerate() {
                norm_stores.insert(idx as u128, driver_value_to_normalized(elem));
            }
            probare_solver::NormalizedValue::Array {
                default: Box::new(probare_solver::NormalizedValue::BitVec {
                    width: 8,
                    value: 0,
                }),
                stores: norm_stores,
            }
        }
    }
}

/// Converts a `probare_driver::Model` into a deterministic `probare_solver::NormalizedModel`.
pub fn driver_model_to_normalized(model: &probare_driver::Model) -> probare_solver::NormalizedModel {
    let mut out = probare_solver::NormalizedModel::default();
    for (k, v) in &model.bindings {
        out.bindings.insert(k.clone(), driver_value_to_normalized(v));
    }
    out
}

/// Infers typed [`probare_repro::ParamSpec`] entries for an LLVM function using both
/// the parsed LLVM IR signature and C source parameter declarations (for signedness/pointer types).
pub fn infer_param_specs(
    func: &probare_llvm::ir::Function,
    c_source: &str,
) -> Vec<probare_repro::ParamSpec> {
    let c_param_types = extract_c_signature_param_types(&func.name, c_source);
    let mut specs = Vec::with_capacity(func.params.len());

    for (idx, (pname, llvm_ty)) in func.params.iter().enumerate() {
        let smt_var = format!("{}.{pname}", func.name);
        let c_hint = c_param_types.get(idx).map(String::as_str);

        let (param_ty, c_type) = match llvm_ty {
            probare_llvm::ir::Type::Int(1) => (probare_repro::ParamType::Bool, "bool".to_string()),
            probare_llvm::ir::Type::Int(w) => {
                let is_unsigned = c_hint.is_some_and(|h| {
                    h.contains("unsigned")
                        || h.contains("uint")
                        || h.contains("size_t")
                        || h.contains("u8")
                        || h.contains("u16")
                        || h.contains("u32")
                        || h.contains("u64")
                });
                let pty = if is_unsigned {
                    probare_repro::ParamType::UInt { bits: *w }
                } else {
                    probare_repro::ParamType::Int { bits: *w }
                };
                let c_ty = c_hint
                    .map(str::to_string)
                    .unwrap_or_else(|| pty.default_c_type());
                (pty, c_ty)
            }
            probare_llvm::ir::Type::Ptr => {
                let ptr_c_ty = c_hint
                    .filter(|h| h.contains('*'))
                    .map(str::to_string)
                    .unwrap_or_else(|| "uint8_t *".to_string());
                let pointee = if ptr_c_ty.contains("int64") || ptr_c_ty.contains("uint64") {
                    probare_repro::ParamType::UInt { bits: 64 }
                } else if ptr_c_ty.contains("int") {
                    probare_repro::ParamType::Int { bits: 32 }
                } else {
                    probare_repro::ParamType::UInt { bits: 8 }
                };
                (
                    probare_repro::ParamType::Ptr {
                        pointee: Box::new(pointee),
                        c_type: ptr_c_ty.clone(),
                    },
                    ptr_c_ty,
                )
            }
            _ => (
                probare_repro::ParamType::UInt { bits: 64 },
                "uint64_t".to_string(),
            ),
        };

        let rust_type = param_ty.default_rust_type();
        specs.push(probare_repro::ParamSpec {
            index: idx,
            name: pname.clone(),
            smt_var,
            ty: param_ty,
            c_type,
            rust_type,
        });
    }

    specs
}

/// Best-effort C parameter type extractor for `<func_name>(...)` declarations.
fn extract_c_signature_param_types(func_name: &str, c_source: &str) -> Vec<String> {
    let needle = format!("{func_name}(");
    let Some(pos) = c_source.find(&needle) else {
        return Vec::new();
    };
    let rest = &c_source[pos + needle.len()..];
    let Some(close) = rest.find(')') else {
        return Vec::new();
    };
    let inner = rest[..close].trim();
    if inner.is_empty() || inner == "void" {
        return Vec::new();
    }

    let mut types = Vec::new();
    for raw_param in inner.split(',') {
        let p = raw_param.trim();
        if p.is_empty() || p == "..." {
            continue;
        }
        // Strip trailing identifier name (preserving any `*` pointer stars).
        if let Some(star_pos) = p.rfind('*') {
            types.push(p[..=star_pos].trim().to_string());
        } else {
            let tokens: Vec<&str> = p.split_whitespace().collect();
            if tokens.len() >= 2 {
                types.push(tokens[..tokens.len() - 1].join(" "));
            } else if let Some(first) = tokens.first() {
                types.push((*first).to_string());
            }
        }
    }
    types
}
