//! Solver subprocess runner with process group timeouts.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::parse::{parse_answer, SolverAnswer};

/// Maximum combined stdout + stderr bytes permitted before terminating process as Crash (16 MiB).
pub const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

fn spawn_capped_reader<R: Read + Send + 'static>(
    mut reader: R,
    total_bytes: Arc<AtomicUsize>,
    cap_exceeded: Arc<AtomicBool>,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            if cap_exceeded.load(Ordering::SeqCst) {
                break;
            }
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let prev = total_bytes.fetch_add(n, Ordering::SeqCst);
                    if prev.saturating_add(n) > MAX_OUTPUT_BYTES {
                        cap_exceeded.store(true, Ordering::SeqCst);
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        buffer
    })
}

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

    let total_bytes = Arc::new(AtomicUsize::new(0));
    let cap_exceeded = Arc::new(AtomicBool::new(false));

    let stdout_handle = child
        .stdout
        .take()
        .map(|s| spawn_capped_reader(s, Arc::clone(&total_bytes), Arc::clone(&cap_exceeded)));
    let stderr_handle = child
        .stderr
        .take()
        .map(|s| spawn_capped_reader(s, Arc::clone(&total_bytes), Arc::clone(&cap_exceeded)));

    let start = Instant::now();
    let poll_interval = Duration::from_millis(5);

    let (exit_status, timed_out) = loop {
        if cap_exceeded.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            break (None, false);
        }

        match child.try_wait()? {
            Some(status) => {
                break (Some(status), false);
            }
            None => {
                if start.elapsed() >= config.timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break (None, true);
                }
                let remaining = config.timeout.saturating_sub(start.elapsed());
                std::thread::sleep(poll_interval.min(remaining));
            }
        }
    };

    let stdout_bytes = stdout_handle
        .map(|h| h.join().unwrap_or_default())
        .unwrap_or_default();
    let stderr_bytes = stderr_handle
        .map(|h| h.join().unwrap_or_default())
        .unwrap_or_default();

    if cap_exceeded.load(Ordering::SeqCst) {
        return Ok(SolverAnswer::Crash);
    }

    if timed_out {
        return Ok(SolverAnswer::Timeout);
    }

    let status = match exit_status {
        Some(s) => s,
        None => return Ok(SolverAnswer::Crash),
    };

    let stdout = String::from_utf8_lossy(&stdout_bytes).to_string();
    let stderr = String::from_utf8_lossy(&stderr_bytes).to_string();
    let exit_code = status.code();
    Ok(parse_answer(&stdout, &stderr, exit_code, false))
}

