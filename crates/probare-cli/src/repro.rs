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
