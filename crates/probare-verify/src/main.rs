//! Standalone offline cryptographic verifier CLI for Probare `.pch` v2 certificates.
//!
//! Zero solver dependencies, zero network access, `< 10 ms` execution.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use probare_verify::{load_verifying_key, verify_one_pch, VerifyOptions, EXIT_VERIFICATION_FAILED};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("usage: probare-verify <file.pch>... --key <file|hex> [--allow-dev-key]");
        return ExitCode::from(EXIT_VERIFICATION_FAILED);
    }

    let mut pch_files: Vec<PathBuf> = Vec::new();
    let mut options = VerifyOptions::default();
    let mut positional_only = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if positional_only {
            pch_files.push(PathBuf::from(arg));
            i += 1;
            continue;
        }
        match arg {
            "--" => {
                positional_only = true;
                i += 1;
            }
            "-k" | "--key" => {
                if i + 1 >= args.len() {
                    eprintln!("✗ FAILED\n  Reason: missing value for --key");
                    return ExitCode::from(EXIT_VERIFICATION_FAILED);
                }
                options.key = Some(args[i + 1].clone());
                i += 2;
            }
            val if val.starts_with("--key=") => {
                options.key = Some(val["--key=".len()..].to_string());
                i += 1;
            }
            "--allow-dev-key" => {
                options.allow_dev_key = true;
                i += 1;
            }
            unknown if unknown.starts_with('-') => {
                eprintln!("✗ FAILED\n  Reason: unrecognized option '{unknown}'");
                return ExitCode::from(EXIT_VERIFICATION_FAILED);
            }
            other => {
                pch_files.push(PathBuf::from(other));
                i += 1;
            }
        }
    }

    if pch_files.is_empty() {
        eprintln!("✗ FAILED\n  Reason: no .pch files provided");
        return ExitCode::from(EXIT_VERIFICATION_FAILED);
    }

    let verifying_key = match load_verifying_key(&options) {
        Ok(vk) => vk,
        Err(e) => {
            eprintln!("✗ FAILED\n  Reason: {e}");
            return ExitCode::from(EXIT_VERIFICATION_FAILED);
        }
    };

    let mut worst_exit: u8 = 0;
    for path in &pch_files {
        match verify_one_pch(path, &verifying_key) {
            Ok(verdict) => {
                let code = verdict.exit_code();
                if code == 10 || (code == 11 && worst_exit == 0) {
                    worst_exit = code;
                }
            }
            Err(reason) => {
                eprintln!("✗ FAILED ({})\n  Reason: {reason}", path.display());
                return ExitCode::from(EXIT_VERIFICATION_FAILED);
            }
        }
    }

    ExitCode::from(worst_exit)
}
