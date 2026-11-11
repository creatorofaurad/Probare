//! Object file emitter using llvm-mc for AVX-512 EVEX targets.

use std::path::Path;
use std::process::Command;

/// Emits an ELF object file from AVX-512 assembly via llvm-mc.
pub fn emit_object_file(assembly: &str, output_obj: &Path) -> Result<(), String> {
    let asm_file = output_obj.with_extension("s");
    std::fs::write(&asm_file, assembly).map_err(|e| e.to_string())?;

    let status = Command::new("llvm-mc")
        .args([
            "--arch=x86-64",
            "--mattr=+avx512f,+avx512vl,+avx512dq",
            "--filetype=obj",
            "-o",
            output_obj.to_str().unwrap(),
            asm_file.to_str().unwrap(),
        ])
        .status()
        .map_err(|e| e.to_string())?;

    if !status.success() {
        return Err("llvm-mc assembly emission failed".to_string());
    }
    std::fs::remove_file(&asm_file).ok();
    Ok(())
}
