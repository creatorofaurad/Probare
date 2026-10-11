//! Solver subprocess runner with process group timeouts.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use crate::parse::{parse_answer, SolverAnswer};

/// Identifies supported solver backends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolverKind {
    /// Z3 theorem prover.
    Z3,
    /// cvc5 SMT solver.
    Cvc5,
    /// Custom solver executable.
    Custom(String),
}

/// Configuration for invoking an external solver process.
#[derive(Clone, Debug)]
pub struct SolverConfig {
    /// Solver kind.
    pub kind: SolverKind,
    /// Path to executable.
    pub binary_path: PathBuf,
    /// Maximum execution time allowed.
    pub timeout: Duration,
    /// Extra command-line arguments.
    pub extra_args: Vec<String>,
}

impl SolverConfig {
    /// Configuration for standard Z3 solver.
    pub fn z3(timeout: Duration) -> Self {
        Self {
            kind: SolverKind::Z3,
            binary_path: PathBuf::from("z3"),
            timeout,
            extra_args: vec!["-in".to_string(), "-smt2".to_string()],
        }
    }

    /// Configuration for standard cvc5 solver.
    pub fn cvc5(timeout: Duration) -> Self {
        Self {
            kind: SolverKind::Cvc5,
            binary_path: PathBuf::from("cvc5"),
            timeout,
            extra_args: vec![
                "--lang=smt2".to_string(),
                "--produce-models".to_string(),
            ],
        }
    }


    /// Configuration for a custom solver command.
    pub fn custom(binary: impl Into<PathBuf>, timeout: Duration, extra_args: Vec<String>) -> Self {
        let path = binary.into();
        let name = path.to_string_lossy().to_string();
        Self {
            kind: SolverKind::Custom(name),
            binary_path: path,
            timeout,
            extra_args,
        }
    }
}

/// Checks whether an executable tool is available in the system PATH.
pub fn is_available(tool_name: &str) -> bool {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(tool_name);
            if candidate.is_file() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Ok(meta) = candidate.metadata() {
                        if meta.permissions().mode() & 0o111 != 0 {
                            return true;
                        }
                    }
                }
                #[cfg(not(unix))]
                return true;
            }
        }
    }
    false
}

/// Runs a solver as a subprocess with a timeout, passing the SMT-LIB 2 script on stdin.
///
/// On timeout, the child's process group is killed to ensure no orphaned processes remain.
pub fn run_solver(config: &SolverConfig, smt_script: &str) -> Result<SolverAnswer, std::io::Error> {
    if matches!(config.kind, SolverKind::Z3 | SolverKind::Cvc5) {
        let (_ver, approved) = crate::manifest::get_solver_version_info(&config.binary_path);
        if !approved {
            return Ok(SolverAnswer::Unknown);
        }
    }

    let mut cmd = Command::new(&config.binary_path);
    cmd.args(&config.extra_args);
    cmd.stdin(Stdio::piped());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = cmd.spawn()?;

    if let Some(mut stdin) = child.stdin.take() {
        let script_bytes = smt_script.as_bytes().to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&script_bytes);
        });
    }

    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let output = child.wait_with_output();
        let _ = tx.send(output);
    });

    match rx.recv_timeout(config.timeout) {
        Ok(Ok(output)) => {
            let _ = worker.join();
            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            let exit_code = output.status.code();
            Ok(parse_answer(&stdout, &stderr, exit_code, false))
        }
        Ok(Err(_io_err)) => {
            let _ = worker.join();
            Ok(SolverAnswer::Crash)
        }
        Err(RecvTimeoutError::Timeout) => {
            #[cfg(unix)]
            {
                let _ = Command::new("/usr/bin/kill")
                    .args(["-s", "KILL", &format!("-{}", pid)])
                    .status();
                let _ = Command::new("/usr/bin/kill")
                    .args(["-s", "KILL", &format!("{}", pid)])
                    .status();
            }
            let _ = worker.join();
            Ok(SolverAnswer::Timeout)
        }
        Err(RecvTimeoutError::Disconnected) => {
            let _ = worker.join();
            Ok(SolverAnswer::Crash)
        }
    }
}
