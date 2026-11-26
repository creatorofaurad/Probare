//! Linux kernel KUnit reproducer (`kunit_repro_<fn>.c`) and QEMU+KASAN launcher emitter.
//!
//! Reuses [`crate::heap_synth`] with [`AllocBackend::KUnit`] (`kunit_kzalloc` / `kunit_kfree`)
//! to materialize symbolic kernel heap allocations inside a self-contained KUnit test suite.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::emit_c::sanitize_ident;
use crate::heap_synth::{AllocBackend, HeapPlan};
use crate::model_extract::{ConcreteModel, ConcreteVal, ObligationKind, ParamSpec, ReproError};

/// Target Linux kernel function specification for KUnit harness generation.
#[derive(Clone, Debug)]
pub struct KernelTargetSpec {
    /// Kernel function under test (e.g. `"handle___kvm_adjust_pc"`).
    pub func_name: String,
    /// Violated obligation canonical label.
    pub obligation_label: String,
    /// Violated obligation classification.
    pub obligation_kind: ObligationKind,
    /// Kernel headers required to declare the target function (e.g. `"linux/io_uring.h"`).
    pub kernel_headers: Vec<String>,
    /// Optional extern C prototype emitted when no header declares the target symbol.
    pub extern_prototype: Option<String>,
    /// Ordered function parameter specifications.
    pub params: Vec<ParamSpec>,
    /// Optional path to the Linux kernel source tree for `run_qemu_kasan.sh`.
    pub kernel_tree: Option<PathBuf>,
}

/// Artifacts emitted by [`emit_kunit_reproducer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmittedKUnitRepro {
    /// Path to `kunit_repro_<fn>.c`.
    pub kunit_c_path: PathBuf,
    /// Path to executable `run_qemu_kasan.sh`.
    pub qemu_script_path: PathBuf,
    /// Complete KUnit C source text.
    pub kunit_source: String,
    /// Complete QEMU+KASAN bash launcher text.
    pub qemu_script: String,
}

/// Renders a standalone Linux KUnit C test file using `kunit_kzalloc` from `heap_synth.rs`.
pub fn render_kunit_reproducer(
    target: &KernelTargetSpec,
    model: &ConcreteModel,
    heap: &HeapPlan,
) -> Result<String, ReproError> {
    let safe_fn = sanitize_ident(&target.func_name);
    let mut c = String::with_capacity(2048);

    c.push_str("/* SPDX-License-Identifier: GPL-2.0 */\n");
    c.push_str("/*\n");
    c.push_str(" * Probare Auto-Synthesized Linux KUnit + KASAN Reproducer\n");
    c.push_str(&format!(" * Target Function : {}\n", target.func_name));
    c.push_str(&format!(" * Obligation      : {}\n", target.obligation_label));
    c.push_str(&format!(
        " * Kind            : {}\n",
        target.obligation_kind.as_str()
    ));
    c.push_str(" */\n\n");

    c.push_str("#include <kunit/test.h>\n");
    c.push_str("#include <linux/kernel.h>\n");
    c.push_str("#include <linux/slab.h>\n");
    c.push_str("#include <linux/string.h>\n");
    c.push_str("#include <linux/types.h>\n");
    for hdr in &target.kernel_headers {
        c.push_str(&format!("#include <{hdr}>\n"));
    }
    c.push('\n');

    if let Some(ref proto) = target.extern_prototype {
        c.push_str(proto);
        if !proto.ends_with(';') {
            c.push(';');
        }
        c.push_str("\n\n");
    }

    c.push_str(&format!(
        "static void probare_kunit_repro_{safe_fn}(struct kunit *test)\n{{\n"
    ));
    c.push_str(&heap.render_setup_c(AllocBackend::KUnit, "\t"));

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
        let ktype = c_type_to_kernel_type(&param.c_type);
        match val {
            ConcreteVal::Int { bits, value } => {
                if *bits <= 32 {
                    let v32 = *value as i32;
                    if v32 == i32::MIN {
                        c.push_str(&format!("\t{ktype} {arg_var} = (-2147483647 - 1);\n"));
                    } else {
                        c.push_str(&format!("\t{ktype} {arg_var} = {v32};\n"));
                    }
                } else {
                    let v64 = *value as i64;
                    if v64 == i64::MIN {
                        c.push_str(&format!(
                            "\t{ktype} {arg_var} = (-9223372036854775807LL - 1LL);\n"
                        ));
                    } else {
                        c.push_str(&format!("\t{ktype} {arg_var} = {v64}LL;\n"));
                    }
                }
            }
            ConcreteVal::UInt { bits, value } => {
                if *bits <= 32 {
                    c.push_str(&format!(
                        "\t{ktype} {arg_var} = {}U;\n",
                        (*value & 0xffff_ffff) as u32
                    ));
                } else {
                    c.push_str(&format!(
                        "\t{ktype} {arg_var} = {}ULL;\n",
                        (*value & u128::from(u64::MAX)) as u64
                    ));
                }
            }
            ConcreteVal::Bool(b) => {
                let lit = if *b { "true" } else { "false" };
                c.push_str(&format!("\tbool {arg_var} = {lit};\n"));
            }
            ConcreteVal::Ptr { raw_addr, target } => {
                let expr = heap.rewrite_pointer_c(*raw_addr, *target, &ktype);
                c.push_str(&format!("\t{ktype} {arg_var} = {expr};\n"));
            }
            ConcreteVal::Struct { name, bytes, .. } => {
                c.push_str(&format!("\t{name} {arg_var};\n"));
                c.push_str(&format!("\tmemset(&{arg_var}, 0, sizeof({arg_var}));\n"));
                if !bytes.is_empty() {
                    c.push_str(&format!("\tu8 *{arg_var}_raw = (u8 *)&{arg_var};\n"));
                    for (&off, &b) in bytes {
                        c.push_str(&format!(
                            "\tif ({off}ULL < sizeof({arg_var})) {{ {arg_var}_raw[{off}ULL] = 0x{b:02x}U; }}\n"
                        ));
                    }
                }
            }
            ConcreteVal::Array { .. } => {
                c.push_str(&format!("\t{ktype} {arg_var} = {{ 0 }};\n"));
            }
        }
        call_args.push(arg_var);
    }

    c.push_str(&format!(
        "\t(void){}({});\n",
        target.func_name,
        call_args.join(", ")
    ));
    c.push_str(&heap.render_cleanup_c(AllocBackend::KUnit, "\t"));
    c.push_str("}\n\n");

    c.push_str(&format!(
        "static struct kunit_case probare_{safe_fn}_test_cases[] = {{\n"
    ));
    c.push_str(&format!(
        "\tKUNIT_CASE(probare_kunit_repro_{safe_fn}),\n"
    ));
    c.push_str("\t{}\n};\n\n");

    c.push_str(&format!(
        "static struct kunit_suite probare_{safe_fn}_test_suite = {{\n"
    ));
    c.push_str(&format!("\t.name = \"probare_repro_{safe_fn}\",\n"));
    c.push_str(&format!(
        "\t.test_cases = probare_{safe_fn}_test_cases,\n"
    ));
    c.push_str("};\n\n");
    c.push_str(&format!(
        "kunit_test_suite(probare_{safe_fn}_test_suite);\n"
    ));
    c.push_str("MODULE_LICENSE(\"GPL\");\n");

    Ok(c)
}

fn c_type_to_kernel_type(c_type: &str) -> String {
    match c_type.trim() {
        "uint8_t" => "u8".to_string(),
        "uint16_t" => "u16".to_string(),
        "uint32_t" => "u32".to_string(),
        "uint64_t" => "u64".to_string(),
        "int8_t" => "s8".to_string(),
        "int16_t" => "s16".to_string(),
        "int32_t" => "s32".to_string(),
        "int64_t" => "s64".to_string(),
        "uint8_t *" => "u8 *".to_string(),
        "uint32_t *" => "u32 *".to_string(),
        "uint64_t *" => "u64 *".to_string(),
        other => other.to_string(),
    }
}

/// Renders the pure-bash `run_qemu_kasan.sh` launcher script for QEMU + KUnit + KASAN validation.
pub fn render_qemu_kasan_script(target: &KernelTargetSpec, kunit_filename: &str) -> String {
    let safe_fn = sanitize_ident(&target.func_name);
    let tree_default = target
        .kernel_tree
        .as_ref()
        .map_or_else(|| "${KERNEL_TREE:-/usr/src/linux}".to_string(), |p| {
            format!("${{KERNEL_TREE:-{}}}", p.to_string_lossy())
        });

    format!(
        "#!/usr/bin/env bash\n\
set -euo pipefail\n\
# Probare KUnit + KASAN QEMU Validation Launcher for {fn_name}\n\
DIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\n\
KERNEL_TREE=\"{tree_default}\"\n\
BUILD_DIR=\"$DIR/kunit_build\"\n\
mkdir -p \"$BUILD_DIR\"\n\
\n\
cat > \"$BUILD_DIR/kunit_kasan.config\" << 'EOF'\n\
CONFIG_KUNIT=y\n\
CONFIG_KUNIT_ALL_TESTS=n\n\
CONFIG_KASAN=y\n\
CONFIG_KASAN_INLINE=y\n\
CONFIG_KASAN_KUNIT_TEST=n\n\
CONFIG_UBSAN=y\n\
CONFIG_UBSAN_BOUNDS=y\n\
CONFIG_UBSAN_SHIFT=y\n\
CONFIG_DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT=y\n\
CONFIG_FRAME_POINTER=y\n\
CONFIG_SERIAL_8250=y\n\
CONFIG_SERIAL_8250_CONSOLE=y\n\
EOF\n\
\n\
if [ ! -d \"$KERNEL_TREE\" ]; then\n\
    echo \"error: set KERNEL_TREE to a configured Linux source checkout\" >&2\n\
    exit 1\n\
fi\n\
\n\
cp \"$DIR/{kunit_filename}\" \"$KERNEL_TREE/lib/{kunit_filename}\"\n\
make -C \"$KERNEL_TREE\" O=\"$BUILD_DIR\" ARCH=x86_64 defconfig\n\
\"$KERNEL_TREE/scripts/kconfig/merge_config.sh\" -m -O \"$BUILD_DIR\" \\\n\
    \"$BUILD_DIR/.config\" \"$BUILD_DIR/kunit_kasan.config\"\n\
make -C \"$KERNEL_TREE\" O=\"$BUILD_DIR\" ARCH=x86_64 olddefconfig\n\
make -C \"$KERNEL_TREE\" O=\"$BUILD_DIR\" ARCH=x86_64 -j\"$(nproc)\" bzImage\n\
\n\
qemu-system-x86_64 \\\n\
    -machine q35 -m 1024 -nographic -no-reboot \\\n\
    -kernel \"$BUILD_DIR/arch/x86/boot/bzImage\" \\\n\
    -append \"console=ttyS0 kunit.enable=1 kunit.filter_glob=probare_repro_{safe_fn} kasan.fault=panic panic=-1\" \\\n\
    2>&1 | tee \"$DIR/kasan_crash.log\"\n\
\n\
grep -qE \"BUG: KASAN:|UBSAN:|Kernel panic\" \"$DIR/kasan_crash.log\"\n",
        fn_name = target.func_name,
    )
}

/// Emits `kunit_repro_<fn>.c` and executable `run_qemu_kasan.sh` into `out_dir`.
pub fn emit_kunit_reproducer(
    target: &KernelTargetSpec,
    model: &ConcreteModel,
    heap: &HeapPlan,
    out_dir: &Path,
) -> Result<EmittedKUnitRepro, ReproError> {
    fs::create_dir_all(out_dir)
        .map_err(|e| ReproError::Io(format!("failed to create '{}': {e}", out_dir.display())))?;

    let safe_fn = sanitize_ident(&target.func_name);
    let kunit_filename = format!("kunit_repro_{safe_fn}.c");
    let kunit_c_path = out_dir.join(&kunit_filename);
    let qemu_script_path = out_dir.join("run_qemu_kasan.sh");

    let kunit_source = render_kunit_reproducer(target, model, heap)?;
    let qemu_script = render_qemu_kasan_script(target, &kunit_filename);

    fs::write(&kunit_c_path, &kunit_source).map_err(|e| {
        ReproError::Io(format!(
            "failed to write '{}': {e}",
            kunit_c_path.display()
        ))
    })?;
    fs::write(&qemu_script_path, &qemu_script).map_err(|e| {
        ReproError::Io(format!(
            "failed to write '{}': {e}",
            qemu_script_path.display()
        ))
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&qemu_script_path)
            .map_err(|e| ReproError::Io(format!("stat '{}': {e}", qemu_script_path.display())))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&qemu_script_path, perms).map_err(|e| {
            ReproError::Io(format!("chmod '{}': {e}", qemu_script_path.display()))
        })?;
    }

    Ok(EmittedKUnitRepro {
        kunit_c_path,
        qemu_script_path,
        kunit_source,
        qemu_script,
    })
}
