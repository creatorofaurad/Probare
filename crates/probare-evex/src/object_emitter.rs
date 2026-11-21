//! Object file emitter using `llvm-mc` for AVX-512 EVEX targets.

use std::path::Path;
use std::process::Command;

/// Emits an ELF object file from AVX-512 assembly via `llvm-mc`.
pub fn emit_object_file(assembly: &str, output_obj: &Path) -> Result<(), String> {
    let asm_file = output_obj.with_extension("s");
    std::fs::write(&asm_file, assembly).map_err(|e| e.to_string())?;

    let status = Command::new("llvm-mc")
        .arg("--arch=x86-64")
        .arg("--mattr=+avx512f,+avx512vl,+avx512dq")
        .arg("--filetype=obj")
        .arg("-o")
        .arg(output_obj.as_os_str())
        .arg(asm_file.as_os_str())
        .status()
        .map_err(|e| e.to_string())?;

    if !status.success() {
        return Err("llvm-mc assembly emission failed".to_string());
    }
    std::fs::remove_file(&asm_file).ok();
    Ok(())
}
