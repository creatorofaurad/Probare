//! Z3 Spacer Constrained Horn Clause (CHC) invariant synthesis helper.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::chc_emitter::parse_invariant;
use crate::{run_solver, SolverOutcome};

/// Structured representation of a synthesized inductive loop invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InductiveInvariant {
    /// Initiation obligation formula string.
    pub initiation: String,
    /// Consecution obligation formula string.
    pub consecution: String,
    /// Safety implication formula string.
    pub safety: String,
    /// Raw SMT-LIB2 invariant body synthesized by Spacer.
    pub raw: String,
}

/// Synchronous result returned by Z3 Spacer when checking a Constrained Horn Clause system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpacerVerdict {
    /// CHC system is satisfiable: an inductive invariant exists and `Bad` is unreachable.
    Safe {
        /// Extracted inductive invariant body when available.
        invariant: Option<String>,
        /// Raw Z3 stdout transcript.
        raw_output: String,
    },
    /// CHC system is unsatisfiable: a concrete transition path reaches `Bad`.
    Unsafe {
        /// Raw Z3 refutation/counterexample transcript.
        counterexample: String,
    },
    /// Z3 returned `unknown` or an unrecognized status.
    Unknown {
        /// Raw Z3 stdout/stderr output.
        raw_output: String,
    },
    /// Spacer exceeded the configured wall-clock timeout.
    Timeout,
    /// Failed to spawn or communicate with Z3.
    Error(String),
}

/// Synchronously runs Z3 Spacer on a complete SMT-LIB2 `(set-logic HORN)` CHC script.
///
/// Enforces optional `-memory:<MB>` cap and a hard wall-clock timeout using safe
/// process-group isolation (zero `unsafe`).
pub fn solve_chc_spacer_sync(
    chc_script: &str,
    timeout_secs: u64,
    memory_mb: Option<u64>,
) -> SpacerVerdict {
    let mut cmd = Command::new("z3");
    cmd.arg("-in").arg("-smt2");
    if let Some(mb) = memory_mb {
        cmd.arg(format!("-memory:{mb}"));
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return SpacerVerdict::Error(format!("failed to spawn z3: {e}")),
    };

    if let Some(mut stdin) = child.stdin.take() {
        let bytes = chc_script.as_bytes().to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        });
    }

    let stdout_h = child.stdout.take().map(|mut s| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });
    let stderr_h = child.stderr.take().map(|mut s| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });

    let deadline = Duration::from_secs(timeout_secs.max(1));
    let start = Instant::now();
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return SpacerVerdict::Error(format!("wait error on z3 spacer: {e}"));
            }
        }
    }

    let stdout = stdout_h.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr = stderr_h.and_then(|h| h.join().ok()).unwrap_or_default();

    if timed_out {
        return SpacerVerdict::Timeout;
    }

    let first_status = stdout
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with(';'))
        .unwrap_or("");

    if first_status == "sat" {
        let inv = parse_invariant(&stdout);
        SpacerVerdict::Safe {
            invariant: inv,
            raw_output: stdout,
        }
    } else if first_status == "unsat" {
        SpacerVerdict::Unsafe {
            counterexample: stdout,
        }
    } else {
        SpacerVerdict::Unknown {
            raw_output: if stderr.is_empty() {
                stdout
            } else {
                format!("{stdout}\n{stderr}")
            },
        }
    }
}

/// Synthesizes an inductive invariant for a loop via Z3 Spacer.
///
/// Returns the invariant expression if Spacer finds a valid Horn model within `timeout_secs`.
pub async fn synthesize_invariant(chc_query: &str, timeout_secs: u64) -> Option<String> {
    let mut payload = String::new();
    payload.push_str("(set-logic HORN)\n");
    payload.push_str("(set-option :engine spacer)\n");
    payload.push_str("(set-option :produce-proofs true)\n");
    payload.push_str(chc_query);
    payload.push_str("\n(query Bad :print-certificate true)\n");

    let timeout_dur = Duration::from_secs(timeout_secs);
    match run_solver("z3", &["-in"], &payload, timeout_dur).await {
        Ok(SolverOutcome::UnsatWithProof(proof)) => parse_invariant(&proof),
        Ok(SolverOutcome::Sat(model)) => parse_invariant(&model),
        _ => None,
    }
}
