//! Solver subprocess runner with process group timeouts and output/query budgets.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::manifest::{check_solver_binary, resolve_executable_path, SolverCheckStatus};
use crate::parse::{parse_answer, SolverAnswer};

/// Maximum combined stdout + stderr bytes permitted before terminating process as Crash (16 MiB).
pub const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

/// Maximum SMT-LIB 2 query byte size permitted before short-circuiting with
/// [`SolverAnswer::SkippedQueryBudget`] without spawning a solver subprocess (4 MiB).
pub const MAX_QUERY_BYTES: usize = 4 * 1024 * 1024;

/// Sends `SIGKILL` to the entire process group rooted at `pid` without FFI.
///
/// Paired with `CommandExt::process_group(0)` so `pgid == pid`, ensuring zero orphan
/// descendants survive a timeout or output-cap termination.
fn kill_process_group_sigkill(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(unix)]
    {
        let neg_pgid = format!("-{pid}");
        let _ = Command::new("kill")
            .args(["-9", &neg_pgid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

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
    /// Custom solver executable (bypasses built-in version manifest checks).
    Custom(String),
}

impl SolverKind {
    const fn logical_name(&self) -> Option<&'static str> {
        match self {
            Self::Z3 => Some("z3"),
            Self::Cvc5 => Some("cvc5"),
            Self::Custom(_) => None,
        }
    }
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
            extra_args: vec!["--lang=smt2".to_string(), "--produce-models".to_string()],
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

/// Checks whether an executable tool is available on disk or in the system `PATH`.
pub fn is_available(tool_name: &str) -> bool {
    resolve_executable_path(Path::new(tool_name)).is_some()
}

struct RawProcessOutput {
    stdout: String,
    stderr: String,
    exit_code: Option<i32>,
    timed_out: bool,
    cap_exceeded: bool,
}

fn execute_process(
    config: &SolverConfig,
    smt_script: &str,
) -> Result<RawProcessOutput, std::io::Error> {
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
    let child_pid = child.id();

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
            kill_process_group_sigkill(child_pid);
            let _ = child.kill();
            let _ = child.wait();
            break (None, false);
        }

        match child.try_wait()? {
            Some(status) => break (Some(status), false),
            None => {
                if start.elapsed() >= config.timeout {
                    kill_process_group_sigkill(child_pid);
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

    Ok(RawProcessOutput {
        stdout: String::from_utf8_lossy(&stdout_bytes).to_string(),
        stderr: String::from_utf8_lossy(&stderr_bytes).to_string(),
        exit_code: exit_status.and_then(|s| s.code()),
        timed_out,
        cap_exceeded: cap_exceeded.load(Ordering::SeqCst),
    })
}

/// Runs a solver as a subprocess with a timeout, passing the SMT-LIB 2 script on stdin.
///
/// Queries exceeding [`MAX_QUERY_BYTES`] short-circuit immediately with
/// [`SolverAnswer::SkippedQueryBudget`] without spawning any subprocess.
/// Missing executables return [`SolverAnswer::Missing`] rather than
/// [`SolverAnswer::UnapprovedVersion`]. On timeout or output-cap exhaustion, the child's
/// process group is killed to ensure no orphaned processes remain.
pub fn run_solver(config: &SolverConfig, smt_script: &str) -> Result<SolverAnswer, std::io::Error> {
    if smt_script.len() > MAX_QUERY_BYTES {
        return Ok(SolverAnswer::SkippedQueryBudget);
    }

    if let Some(solver_name) = config.kind.logical_name() {
        match check_solver_binary(&config.binary_path, Some(solver_name)) {
            SolverCheckStatus::Approved { .. } => {}
            SolverCheckStatus::Missing => return Ok(SolverAnswer::Missing),
            SolverCheckStatus::Unapproved { .. } => return Ok(SolverAnswer::UnapprovedVersion),
        }
    } else if resolve_executable_path(&config.binary_path).is_none() {
        return Ok(SolverAnswer::Missing);
    }

    let raw = match execute_process(config, smt_script) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(SolverAnswer::Missing),
        Err(e) => return Err(e),
    };
    if raw.cap_exceeded || raw.exit_code.is_none() && !raw.timed_out {
        return Ok(SolverAnswer::Crash);
    }
    if raw.timed_out {
        return Ok(SolverAnswer::Timeout);
    }
    Ok(parse_answer(&raw.stdout, &raw.stderr, raw.exit_code, false))
}
