//! Strict `/proc/<pid>/status` `VmRSS` enforcement, `z3 -memory:<MB>` flag generation,
//! safe process-group `SIGKILL` timeout handling, and recycled worker thresholds.
//!
//! Strictly `#![forbid(unsafe_code)]`: never uses `RLIMIT_AS`, `pre_exec`, or FFI.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::ScanError;

/// Default maximum total RSS budget in MiB (`2048`).
pub const DEFAULT_MAX_RAM_MB: u64 = 2048;

/// Maximum files processed per recycled worker subprocess before forced exit/respawn.
pub const WORKER_RECYCLE_BATCH: usize = 16;

/// Maximum combined stdout + stderr capture bytes for any guarded subprocess (16 MiB).
pub const MAX_GUARDED_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

/// Memory and wall-clock enforcement parameters for `probare verify` and child solvers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RssLimits {
    /// Total RAM ceiling in MiB (`--max-ram-mb`, default `2048`).
    pub max_ram_mb: u64,
    /// Per-worker RSS cap in MiB triggering worker recycle or kill.
    pub worker_rss_cap_mb: u64,
    /// Per-Z3 invocation `-memory:<MB>` cap in MiB.
    pub solver_mem_mb: u64,
    /// Hard wall-clock timeout per guarded subprocess invocation.
    pub command_timeout: Duration,
}

impl Default for RssLimits {
    fn default() -> Self {
        Self::from_max_ram_mb(DEFAULT_MAX_RAM_MB)
    }
}

impl RssLimits {
    /// Derives balanced worker and solver RAM ceilings from `--max-ram-mb`.
    pub fn from_max_ram_mb(max_ram_mb: u64) -> Self {
        let clamped_max = max_ram_mb.max(128);
        let worker_rss_cap_mb = (clamped_max / 2).clamp(64, clamped_max.saturating_sub(32).max(64));
        let solver_mem_mb = (clamped_max / 3).clamp(64, worker_rss_cap_mb);
        Self {
            max_ram_mb: clamped_max,
            worker_rss_cap_mb,
            solver_mem_mb,
            command_timeout: Duration::from_secs(30),
        }
    }

    /// Formats the canonical Z3 memory-cap CLI option (`-memory:<MB>`).
    pub fn z3_memory_arg(&self) -> String {
        format!("-memory:{}", self.solver_mem_mb)
    }
}

/// Reads `VmRSS` in KiB for `pid` from `/proc/<pid>/status`.
pub fn read_proc_vm_rss_kb(pid: u32) -> Option<u64> {
    let status_path = format!("/proc/{pid}/status");
    let content = fs::read_to_string(status_path).ok()?;
    parse_vm_rss_kb(&content)
}

/// Parses the `VmRSS:` line from Linux `/proc/<pid>/status` content into KiB.
pub fn parse_vm_rss_kb(proc_status: &str) -> Option<u64> {
    for line in proc_status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let num_str = rest.split_whitespace().next()?;
            return num_str.parse::<u64>().ok();
        }
    }
    None
}

/// Returns the current process `VmRSS` in KiB (or `0` on non-Linux systems).
pub fn current_process_rss_kb() -> u64 {
    read_proc_vm_rss_kb(std::process::id()).unwrap_or(0)
}

/// Returns the current process `VmRSS` in MiB (rounded up).
pub fn current_process_rss_mb() -> u64 {
    current_process_rss_kb().div_ceil(1024)
}

/// Sums `VmRSS` in KiB across `root_pid` and all direct/indirect child processes via `/proc`.
pub fn read_process_tree_rss_kb(root_pid: u32) -> u64 {
    let mut visited: BTreeSet<u32> = BTreeSet::new();
    let mut stack: Vec<u32> = vec![root_pid];
    let mut total_kb: u64 = 0;

    while let Some(pid) = stack.pop() {
        if !visited.insert(pid) {
            continue;
        }
        if let Some(kb) = read_proc_vm_rss_kb(pid) {
            total_kb = total_kb.saturating_add(kb);
        }
        let task_dir = format!("/proc/{pid}/task");
        if let Ok(tasks) = fs::read_dir(task_dir) {
            for entry in tasks.flatten() {
                let children_path = entry.path().join("children");
                if let Ok(children_txt) = fs::read_to_string(children_path) {
                    for tok in children_txt.split_whitespace() {
                        if let Ok(child_pid) = tok.parse::<u32>() {
                            if !visited.contains(&child_pid) {
                                stack.push(child_pid);
                            }
                        }
                    }
                }
            }
        }
    }

    total_kb
}

/// Sends `SIGKILL` to the entire process group rooted at `pid` without `unsafe` FFI.
///
/// Works with subprocesses spawned using `CommandExt::process_group(0)` so `pgid == pid`.
pub fn kill_process_group_sigkill(pid: u32) {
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

/// Termination mode of [`run_guarded_command`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuardedTermination {
    /// Subprocess exited naturally with the given status code.
    Completed(Option<i32>),
    /// Subprocess exceeded wall-clock timeout and its process group received `SIGKILL`.
    Timeout,
    /// Subprocess tree exceeded configured `VmRSS` cap and its process group received `SIGKILL`.
    RssExceeded {
        /// Peak observed RSS in MiB.
        observed_mb: u64,
        /// Configured ceiling in MiB.
        limit_mb: u64,
    },
    /// Subprocess exceeded stdout/stderr byte cap and its process group received `SIGKILL`.
    OutputCapExceeded,
}

/// Captured stdout, stderr, peak RSS, and termination status from [`run_guarded_command`].
#[derive(Clone, Debug)]
pub struct GuardedOutput {
    /// Captured stdout text (bounded to 16 MiB).
    pub stdout: String,
    /// Captured stderr text (bounded to 16 MiB).
    pub stderr: String,
    /// Termination classification.
    pub termination: GuardedTermination,
    /// Peak observed child process-tree `VmRSS` in KiB.
    pub peak_rss_kb: u64,
    /// Wall-clock duration in milliseconds.
    pub elapsed_ms: u64,
}

fn spawn_bounded_reader<R: Read + Send + 'static>(
    mut reader: R,
    total_bytes: Arc<AtomicUsize>,
    cap_hit: Arc<AtomicBool>,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            if cap_hit.load(Ordering::SeqCst) {
                break;
            }
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let prev = total_bytes.fetch_add(n, Ordering::SeqCst);
                    if prev.saturating_add(n) > MAX_GUARDED_OUTPUT_BYTES {
                        cap_hit.store(true, Ordering::SeqCst);
                        break;
                    }
                    out.extend_from_slice(&buf[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        out
    })
}

/// Runs `cmd` in its own process group while strictly monitoring `/proc/<pid>/status` `VmRSS`
/// and enforcing wall-clock timeout via process-group `SIGKILL`.
pub fn run_guarded_command(
    cmd: &mut Command,
    limits: &RssLimits,
) -> Result<GuardedOutput, ScanError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = cmd.spawn().map_err(|e| {
        ScanError::Io(format!("failed to spawn guarded subprocess: {e}"))
    })?;
    let child_pid = child.id();

    let total_bytes = Arc::new(AtomicUsize::new(0));
    let cap_hit = Arc::new(AtomicBool::new(false));
    let stdout_h = child
        .stdout
        .take()
        .map(|s| spawn_bounded_reader(s, Arc::clone(&total_bytes), Arc::clone(&cap_hit)));
    let stderr_h = child
        .stderr
        .take()
        .map(|s| spawn_bounded_reader(s, Arc::clone(&total_bytes), Arc::clone(&cap_hit)));

    let start = Instant::now();
    let poll = Duration::from_millis(15);
    let mut peak_rss_kb: u64 = 0;

    let termination = loop {
        if cap_hit.load(Ordering::SeqCst) {
            kill_process_group_sigkill(child_pid);
            let _ = child.kill();
            let _ = child.wait();
            break GuardedTermination::OutputCapExceeded;
        }

        let tree_kb = read_process_tree_rss_kb(child_pid);
        if tree_kb > peak_rss_kb {
            peak_rss_kb = tree_kb;
        }
        let tree_mb = tree_kb.div_ceil(1024);
        let self_mb = current_process_rss_mb();

        if tree_mb > limits.worker_rss_cap_mb || self_mb.saturating_add(tree_mb) > limits.max_ram_mb
        {
            let limit = if tree_mb > limits.worker_rss_cap_mb {
                limits.worker_rss_cap_mb
            } else {
                limits.max_ram_mb
            };
            let observed = if tree_mb > limits.worker_rss_cap_mb {
                tree_mb
            } else {
                self_mb.saturating_add(tree_mb)
            };
            kill_process_group_sigkill(child_pid);
            let _ = child.kill();
            let _ = child.wait();
            break GuardedTermination::RssExceeded {
                observed_mb: observed,
                limit_mb: limit,
            };
        }

        match child.try_wait()? {
            Some(status) => break GuardedTermination::Completed(status.code()),
            None => {
                if start.elapsed() >= limits.command_timeout {
                    kill_process_group_sigkill(child_pid);
                    let _ = child.kill();
                    let _ = child.wait();
                    break GuardedTermination::Timeout;
                }
                let rem = limits.command_timeout.saturating_sub(start.elapsed());
                std::thread::sleep(poll.min(rem));
            }
        }
    };

    let stdout_bytes = stdout_h.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr_bytes = stderr_h.and_then(|h| h.join().ok()).unwrap_or_default();

    Ok(GuardedOutput {
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        termination,
        peak_rss_kb,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

/// Reason why a recycled verification worker should exit cleanly so the OS reclaims dirty pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecycleReason {
    /// Worker reached the 16-file batch recycle threshold.
    BatchLimitReached(usize),
    /// Worker `VmRSS` reached its configured cap.
    RssCapReached {
        /// Observed worker `VmRSS` in MiB.
        observed_mb: u64,
        /// Configured cap in MiB.
        limit_mb: u64,
    },
}

/// Determines whether a worker subprocess must exit now to reclaim dirty pages.
pub fn should_recycle_worker(
    files_processed: usize,
    worker_pid: u32,
    limits: &RssLimits,
) -> Option<RecycleReason> {
    if files_processed >= WORKER_RECYCLE_BATCH {
        return Some(RecycleReason::BatchLimitReached(files_processed));
    }
    if let Some(rss_kb) = read_proc_vm_rss_kb(worker_pid) {
        let rss_mb = rss_kb.div_ceil(1024);
        if rss_mb >= limits.worker_rss_cap_mb {
            return Some(RecycleReason::RssCapReached {
                observed_mb: rss_mb,
                limit_mb: limits.worker_rss_cap_mb,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_proc_vm_rss_parsing_and_guarded_timeout() {
        let sample = "Name:\tprobare\nVmSize:\t102400 kB\nVmRSS:\t  42112 kB\nThreads:\t1\n";
        assert_eq!(parse_vm_rss_kb(sample), Some(42112));

        // Live `/proc/self/status` must return a positive RSS on Linux.
        let self_kb = current_process_rss_kb();
        assert!(self_kb > 0, "expected positive /proc VmRSS on Linux");

        let limits = RssLimits {
            max_ram_mb: 1024,
            worker_rss_cap_mb: 512,
            solver_mem_mb: 341,
            command_timeout: Duration::from_millis(150),
        };
        assert_eq!(limits.z3_memory_arg(), "-memory:341");

        // Verify process-group SIGKILL enforces hard timeout cleanly.
        let mut slow = Command::new("sleep");
        slow.arg("5");
        let out = match run_guarded_command(&mut slow, &limits) {
            Ok(o) => o,
            Err(e) => panic!("run_guarded_command failed: {e}"),
        };
        assert_eq!(out.termination, GuardedTermination::Timeout);
        assert!(out.elapsed_ms < 2000);

        assert_eq!(
            should_recycle_worker(WORKER_RECYCLE_BATCH, std::process::id(), &limits),
            Some(RecycleReason::BatchLimitReached(WORKER_RECYCLE_BATCH))
        );
    }

    #[test]
    fn test_rss_guard_kills_memory_hungry_subprocess_before_oom() {
        let dir = std::env::temp_dir().join(format!("probare_rss_oom_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);

        // Compile a tiny native C binary that allocates and touches 128 MiB incrementally.
        let c_src = dir.join("rss_hog.c");
        let bin = dir.join("rss_hog.bin");
        let _ = fs::write(
            &c_src,
            r#"#include <stdlib.h>
#include <string.h>
#include <unistd.h>
int main(void) {
    for (int i = 0; i < 32; i++) {
        size_t chunk = 4U * 1024U * 1024U;
        char *p = (char *)malloc(chunk);
        if (!p) return 1;
        memset(p, (i & 0x7f) + 1, chunk);
        usleep(25000);
    }
    return 0;
}
"#,
        );
        let cc = Command::new("clang")
            .args(["-O0"])
            .arg(&c_src)
            .arg("-o")
            .arg(&bin)
            .status();
        assert!(matches!(cc, Ok(s) if s.success()), "clang failed compiling rss_hog.c");

        let tight_limits = RssLimits {
            max_ram_mb: 1024,
            worker_rss_cap_mb: 24,
            solver_mem_mb: 24,
            command_timeout: Duration::from_secs(10),
        };
        let mut cmd = Command::new(&bin);
        let out = match run_guarded_command(&mut cmd, &tight_limits) {
            Ok(o) => o,
            Err(e) => panic!("run_guarded_command failed: {e}"),
        };

        assert!(
            matches!(
                out.termination,
                GuardedTermination::RssExceeded {
                    observed_mb,
                    limit_mb: 24
                } if observed_mb > 24
            ),
            "expected GuardedTermination::RssExceeded before OOM, got {:?}",
            out.termination
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
