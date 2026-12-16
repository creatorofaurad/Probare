//! Solver subprocess runner with process group timeouts and 5-solver Pantheon execution.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use probare_core::{PantheonSlot, SolverResult, PANTHEON_SOLVER_COUNT};

use crate::manifest::{
    verify_pinned_solver, PinnedSolverSpec, SolverPinStatus, PINNED_BITWUZLA, PINNED_CVC5,
    PINNED_MATHSAT5, PINNED_OPENSMT, PINNED_PANTHEON_LOCAL, PINNED_PANTHEON_MATHSAT, PINNED_YICES2,
    PINNED_Z3,
};
use crate::parse::{parse_answer, parse_interpolation_answer, InterpolationAnswer, SolverAnswer};

/// Maximum combined stdout + stderr bytes permitted before terminating process as Crash (16 MiB).
pub const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

/// Maximum SMT-LIB 2 query byte size permitted before short-circuiting with
/// [`SolverAnswer::SkippedQueryBudget`] without spawning a solver subprocess (4 MiB).
pub const MAX_QUERY_BYTES: usize = 4 * 1024 * 1024;

/// Sends `SIGKILL` to the entire process group rooted at `pid` without `unsafe` FFI.
///
/// Paired with `CommandExt::process_group(0)` so `pgid == pid`, ensuring zero orphan
/// descendants survive a timeout, output-cap termination, or early drop.
fn kill_process_group_sigkill(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(unix)]
    {
        let neg_pgid = format!("-{pid}");
        for kill_bin in ["kill", "/bin/kill", "/usr/bin/kill"] {
            if let Ok(status) = Command::new(kill_bin)
                .args(["-9", &neg_pgid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                if status.success() {
                    break;
                }
            }
        }
    }
}

/// RAII guard owning a child spawned into its own Unix process group (`pgid == pid`).
///
/// Dropping the guard before the child has been reaped synchronously `SIGKILL`s the
/// entire process group and reaps the child so no orphaned solver or reproducer processes
/// can leak across panics, early returns, or timeouts.
pub struct ChildGroupGuard {
    child: std::process::Child,
    pid: u32,
    reaped: bool,
}

impl ChildGroupGuard {
    /// Spawns `cmd` inside a fresh process group (`pgid == child.id()` on Unix).
    pub fn spawn(cmd: &mut Command) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let child = cmd.spawn()?;
        let pid = child.id();
        Ok(Self {
            child,
            pid,
            reaped: false,
        })
    }

    /// Returns the OS process identifier (`pgid` on Unix).
    pub fn id(&self) -> u32 {
        self.pid
    }

    /// Mutable access to the underlying `Child` (for taking stdio handles).
    pub fn child_mut(&mut self) -> &mut std::process::Child {
        &mut self.child
    }

    /// Non-blocking status check; marks the guard reaped once the child exits.
    pub fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        match self.child.try_wait() {
            Ok(Some(st)) => {
                self.reaped = true;
                Ok(Some(st))
            }
            other => other,
        }
    }

    /// Synchronously `SIGKILL`s the process group and reaps the child (idempotent).
    pub fn kill_and_reap(&mut self) {
        if !self.reaped {
            kill_process_group_sigkill(self.pid);
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

impl Drop for ChildGroupGuard {
    fn drop(&mut self) {
        self.kill_and_reap();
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
    /// Z3 theorem prover (`5.1.0`).
    Z3,
    /// cvc5 SMT solver (`1.4.2`).
    Cvc5,
    /// Bitwuzla QF_BV / QF_ABV bit-vector specialist (`0.9.1`).
    Bitwuzla,
    /// OpenSMT interpolating solver (local Slot 3 default, SHA-256 pinned).
    OpenSmt,
    /// MathSAT5 interpolating solver (`5.6.8`, alternate Slot 3).
    MathSat5,
    /// Yices 2 SMT-LIB 2 solver (`2.7.0`).
    Yices2,
    /// Custom solver executable.
    Custom(String),
}

impl SolverKind {
    /// Returns the default [`PinnedSolverSpec`] associated with a known solver backend.
    pub const fn default_pin_spec(&self) -> Option<PinnedSolverSpec> {
        match self {
            Self::Z3 => Some(PINNED_Z3),
            Self::Cvc5 => Some(PINNED_CVC5),
            Self::Bitwuzla => Some(PINNED_BITWUZLA),
            Self::OpenSmt => Some(PINNED_OPENSMT),
            Self::MathSat5 => Some(PINNED_MATHSAT5),
            Self::Yices2 => Some(PINNED_YICES2),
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

    /// Configuration for Bitwuzla SMT-LIB 2 solver.
    pub fn bitwuzla(timeout: Duration) -> Self {
        Self {
            kind: SolverKind::Bitwuzla,
            binary_path: PathBuf::from("bitwuzla"),
            timeout,
            extra_args: vec!["--lang=smt2".to_string(), "--produce-models".to_string()],
        }
    }

    /// Configuration for OpenSMT solver running over stdin pipe (`--pipe`).
    pub fn opensmt(timeout: Duration) -> Self {
        Self {
            kind: SolverKind::OpenSmt,
            binary_path: PathBuf::from("opensmt"),
            timeout,
            extra_args: vec!["--pipe".to_string()],
        }
    }

    /// Configuration for MathSAT5 SMT-LIB 2 solver (`-input=smt2`).
    pub fn mathsat5(timeout: Duration) -> Self {
        Self {
            kind: SolverKind::MathSat5,
            binary_path: PathBuf::from("mathsat"),
            timeout,
            extra_args: vec!["-input=smt2".to_string()],
        }
    }

    /// Configuration for Yices 2 SMT-LIB 2 solver (`yices-smt2`).
    pub fn yices2(timeout: Duration) -> Self {
        Self {
            kind: SolverKind::Yices2,
            binary_path: PathBuf::from("yices-smt2"),
            timeout,
            extra_args: Vec::new(),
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

/// Complete configuration for executing the 5-solver Pantheon in parallel.
#[derive(Clone, Debug)]
pub struct PantheonRunnerConfig {
    /// The 5 solver process configurations in canonical [`PantheonSlot`] order.
    pub solvers: [SolverConfig; PANTHEON_SOLVER_COUNT],
    /// Cryptographic version and SHA-256 pinning specs matching each slot.
    pub pins: [PinnedSolverSpec; PANTHEON_SOLVER_COUNT],
    /// Whether to enforce binary SHA-256 pinning (default: `true`).
    pub enforce_pins: bool,
}

impl PantheonRunnerConfig {
    /// Creates the default local 5-solver Pantheon config (Z3, cvc5, Bitwuzla, OpenSMT, Yices 2).
    pub fn local_default(timeout: Duration) -> Self {
        Self {
            solvers: [
                SolverConfig::z3(timeout),
                SolverConfig::cvc5(timeout),
                SolverConfig::bitwuzla(timeout),
                SolverConfig::opensmt(timeout),
                SolverConfig::yices2(timeout),
            ],
            pins: PINNED_PANTHEON_LOCAL,
            enforce_pins: true,
        }
    }

    /// Creates the alternate 5-solver Pantheon config using MathSAT5 5.6.8 in Slot 3.
    pub fn mathsat_default(timeout: Duration) -> Self {
        Self {
            solvers: [
                SolverConfig::z3(timeout),
                SolverConfig::cvc5(timeout),
                SolverConfig::bitwuzla(timeout),
                SolverConfig::mathsat5(timeout),
                SolverConfig::yices2(timeout),
            ],
            pins: PINNED_PANTHEON_MATHSAT,
            enforce_pins: true,
        }
    }
}

/// Deterministic output report from executing all 5 Pantheon solvers concurrently.
#[derive(Clone, Debug)]
pub struct PantheonRunReport {
    /// Raw driver answers indexed by [`PantheonSlot::index`].
    pub answers: [SolverAnswer; PANTHEON_SOLVER_COUNT],
    /// Canonical TCB `probare_core::SolverResult` array indexed by [`PantheonSlot::index`].
    pub core_results: [SolverResult; PANTHEON_SOLVER_COUNT],
    /// Wall-clock milliseconds spent per solver slot (diagnostic only, never affects verdicts).
    pub elapsed_ms: [u64; PANTHEON_SOLVER_COUNT],
}

/// Checks whether an executable tool is available in the system PATH.
pub fn is_available(tool_name: &str) -> bool {
    crate::manifest::resolve_executable_path(std::path::Path::new(tool_name)).is_some()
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

    let mut guard = ChildGroupGuard::spawn(&mut cmd)?;

    if let Some(mut stdin) = guard.child_mut().stdin.take() {
        let script_bytes = smt_script.as_bytes().to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&script_bytes);
        });
    }

    let total_bytes = Arc::new(AtomicUsize::new(0));
    let cap_exceeded = Arc::new(AtomicBool::new(false));

    let stdout_handle = guard
        .child_mut()
        .stdout
        .take()
        .map(|s| spawn_capped_reader(s, Arc::clone(&total_bytes), Arc::clone(&cap_exceeded)));
    let stderr_handle = guard
        .child_mut()
        .stderr
        .take()
        .map(|s| spawn_capped_reader(s, Arc::clone(&total_bytes), Arc::clone(&cap_exceeded)));

    let start = Instant::now();
    let poll_interval = Duration::from_millis(5);

    let (exit_status, timed_out) = loop {
        if cap_exceeded.load(Ordering::SeqCst) {
            guard.kill_and_reap();
            break (None, false);
        }

        match guard.try_wait()? {
            Some(status) => break (Some(status), false),
            None => {
                if start.elapsed() >= config.timeout {
                    guard.kill_and_reap();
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
/// On timeout, the child's process group is killed to ensure no orphaned processes remain.
pub fn run_solver(config: &SolverConfig, smt_script: &str) -> Result<SolverAnswer, std::io::Error> {
    if smt_script.len() > MAX_QUERY_BYTES {
        return Ok(SolverAnswer::SkippedQueryBudget);
    }

    match config.kind {
        SolverKind::Z3 | SolverKind::Cvc5 => {
            let (_ver, approved) = crate::manifest::get_solver_version_info(&config.binary_path);
            if !approved {
                return Ok(SolverAnswer::UnapprovedVersion);
            }
        }
        SolverKind::Bitwuzla | SolverKind::OpenSmt | SolverKind::MathSat5 | SolverKind::Yices2 => {
            if let Some(spec) = config.kind.default_pin_spec() {
                match verify_pinned_solver(&config.binary_path, &spec) {
                    SolverPinStatus::Approved { .. } => {}
                    SolverPinStatus::Missing => return Ok(SolverAnswer::Missing),
                    SolverPinStatus::UnapprovedVersion { .. }
                    | SolverPinStatus::HashMismatch { .. }
                    | SolverPinStatus::IoError(_) => return Ok(SolverAnswer::UnapprovedVersion),
                }
            }
        }
        SolverKind::Custom(_) => {}
    }

    let raw = execute_process(config, smt_script)?;
    if raw.cap_exceeded {
        return Ok(SolverAnswer::Crash);
    }
    if raw.timed_out {
        return Ok(SolverAnswer::Timeout);
    }
    if raw.exit_code.is_none() {
        return Ok(SolverAnswer::Crash);
    }
    Ok(parse_answer(&raw.stdout, &raw.stderr, raw.exit_code, false))
}

/// Runs a single solver with explicit [`PinnedSolverSpec`] validation, mapping spawn/not-found
/// errors directly into [`SolverAnswer::Missing`] or [`SolverAnswer::Crash`].
pub fn run_solver_pinned(
    config: &SolverConfig,
    spec: &PinnedSolverSpec,
    enforce_pin: bool,
    smt_script: &str,
) -> SolverAnswer {
    if smt_script.len() > MAX_QUERY_BYTES {
        return SolverAnswer::SkippedQueryBudget;
    }

    if enforce_pin {
        match verify_pinned_solver(&config.binary_path, spec) {
            SolverPinStatus::Approved { .. } => {}
            SolverPinStatus::Missing => return SolverAnswer::Missing,
            SolverPinStatus::UnapprovedVersion { .. }
            | SolverPinStatus::HashMismatch { .. }
            | SolverPinStatus::IoError(_) => return SolverAnswer::UnapprovedVersion,
        }
    }

    match execute_process(config, smt_script) {
        Ok(raw) => {
            if raw.cap_exceeded {
                SolverAnswer::Crash
            } else if raw.timed_out {
                SolverAnswer::Timeout
            } else if raw.exit_code.is_none() {
                SolverAnswer::Crash
            } else {
                parse_answer(&raw.stdout, &raw.stderr, raw.exit_code, false)
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => SolverAnswer::Missing,
        Err(_) => SolverAnswer::Crash,
    }
}

/// Spawns all 5 Pantheon solvers concurrently using scoped OS threads and returns
/// their deterministically ordered [`PantheonRunReport`].
pub fn run_pantheon(
    config: &PantheonRunnerConfig,
    scripts: &[String; PANTHEON_SOLVER_COUNT],
) -> PantheonRunReport {
    let mut answers_opt: [Option<SolverAnswer>; PANTHEON_SOLVER_COUNT] =
        [None, None, None, None, None];
    let mut elapsed_ms = [0u64; PANTHEON_SOLVER_COUNT];

    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(PANTHEON_SOLVER_COUNT);
        for slot in PantheonSlot::ALL {
            let idx = slot.index();
            let solver_cfg = &config.solvers[idx];
            let pin_spec = &config.pins[idx];
            let enforce = config.enforce_pins;
            let script = &scripts[idx];
            handles.push((
                idx,
                scope.spawn(move || {
                    let t0 = Instant::now();
                    let ans = run_solver_pinned(solver_cfg, pin_spec, enforce, script);
                    (ans, t0.elapsed().as_millis() as u64)
                }),
            ));
        }

        for (idx, handle) in handles {
            match handle.join() {
                Ok((ans, ms)) => {
                    answers_opt[idx] = Some(ans);
                    elapsed_ms[idx] = ms;
                }
                Err(_) => {
                    answers_opt[idx] = Some(SolverAnswer::Crash);
                }
            }
        }
    });

    let answers: [SolverAnswer; PANTHEON_SOLVER_COUNT] = [
        answers_opt[0].take().unwrap_or(SolverAnswer::Crash),
        answers_opt[1].take().unwrap_or(SolverAnswer::Crash),
        answers_opt[2].take().unwrap_or(SolverAnswer::Crash),
        answers_opt[3].take().unwrap_or(SolverAnswer::Crash),
        answers_opt[4].take().unwrap_or(SolverAnswer::Crash),
    ];

    let core_results: [SolverResult; PANTHEON_SOLVER_COUNT] = [
        answers[0].to_core(),
        answers[1].to_core(),
        answers[2].to_core(),
        answers[3].to_core(),
        answers[4].to_core(),
    ];

    PantheonRunReport {
        answers,
        core_results,
        elapsed_ms,
    }
}

/// Invokes a Craig interpolation solver (`OpenSmt` or `MathSat5`) and extracts the interpolant.
pub fn run_interpolator(
    config: &SolverConfig,
    smt_script: &str,
) -> Result<InterpolationAnswer, std::io::Error> {
    if let Some(spec) = config.kind.default_pin_spec() {
        if !verify_pinned_solver(&config.binary_path, &spec).is_approved() {
            return Ok(InterpolationAnswer::Crash);
        }
    }

    let raw = execute_process(config, smt_script)?;
    if raw.cap_exceeded {
        return Ok(InterpolationAnswer::Crash);
    }
    if raw.timed_out {
        return Ok(InterpolationAnswer::Timeout);
    }
    Ok(parse_interpolation_answer(
        &raw.stdout,
        &raw.stderr,
        raw.exit_code,
        false,
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[cfg(unix)]
    fn pgid_alive(pgid: u32) -> bool {
        let neg = format!("-{pgid}");
        Command::new("kill")
            .args(["-0", &neg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    #[cfg(unix)]
    #[test]
    fn child_group_guard_reaps_grandchild_on_drop_and_timeout() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30 & wait"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let guard = ChildGroupGuard::spawn(&mut cmd).expect("spawn sh");
        let pgid = guard.id();
        std::thread::sleep(Duration::from_millis(40));
        assert!(
            pgid_alive(pgid),
            "spawned process group {pgid} should be alive"
        );
        drop(guard);
        std::thread::sleep(Duration::from_millis(20));
        assert!(
            !pgid_alive(pgid),
            "process group {pgid} (including grandchildren) must be dead after Drop"
        );

        let cfg = SolverConfig::custom(
            "sh",
            Duration::from_millis(60),
            vec!["-c".to_string(), "sleep 30 & wait".to_string()],
        );
        let ans = run_solver(&cfg, "").expect("run_solver custom sh");
        assert_eq!(ans, SolverAnswer::Timeout);
    }
}
