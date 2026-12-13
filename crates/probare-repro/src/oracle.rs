//! Live self-validating sanitizer oracle (`clang -fsanitize=address,undefined`).
//!
//! Compiles emitted standalone reproducers with `clang`, executes them in a hard-timeout
//! subprocess (default 2 seconds), parses `stderr` and Unix crash signals, and enforces
//! the **stack-match invariant** so only live crashes matching the violated target
//! function/file are promoted to [`ReproVerdict::ConfirmedBug`].

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::model_extract::ObligationKind;

/// Default hard execution timeout for synthesized reproducer binaries (2 seconds).
pub const DEFAULT_EXEC_TIMEOUT: Duration = Duration::from_secs(2);

/// Classification of the observed live sanitizer or hardware crash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SanitizerKind {
    /// AddressSanitizer report (`ERROR: AddressSanitizer`).
    AddressSanitizer,
    /// UndefinedBehaviorSanitizer report (`runtime error:`).
    UndefinedBehaviorSanitizer,
    /// Segmentation fault (`SIGSEGV` / signal 11).
    SigSegv,
    /// Process abort (`SIGABRT` / signal 6).
    SigAbrt,
    /// Floating-point / integer division exception (`SIGFPE` / signal 8).
    SigFpe,
}

impl SanitizerKind {
    /// Stable machine-readable name for logs and evidence reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AddressSanitizer => "AddressSanitizer",
            Self::UndefinedBehaviorSanitizer => "UndefinedBehaviorSanitizer",
            Self::SigSegv => "SIGSEGV",
            Self::SigAbrt => "SIGABRT",
            Self::SigFpe => "SIGFPE",
        }
    }
}

/// Final empirical validation verdict returned by the live sanitizer oracle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReproVerdict {
    /// Reproducer compiled, executed, and triggered a matching live sanitizer crash.
    ConfirmedBug {
        /// Path to the validated standalone reproducer source file.
        repro_path: PathBuf,
        /// Full captured sanitizer crash log (`stderr` + exit summary).
        crash_log: String,
        /// Observed sanitizer / signal kind.
        sanitizer_kind: SanitizerKind,
    },
    /// Reproducer did not compile, exited cleanly, timed out, or crashed outside the target.
    SpuriousOrUnmodeledEnv {
        /// Human-readable diagnostic explaining why confirmation failed.
        reason: String,
        /// Captured compiler or runtime `stderr`.
        stderr: String,
    },
}

impl ReproVerdict {
    /// Returns `true` iff this verdict is [`ReproVerdict::ConfirmedBug`].
    pub const fn is_confirmed(&self) -> bool {
        matches!(self, Self::ConfirmedBug { .. })
    }
}

/// Configuration for [`validate_c_reproducer`].
#[derive(Clone, Debug)]
pub struct OracleConfig {
    /// Target function name that must appear in the crash stack trace.
    pub target_fn: String,
    /// Target source file path whose basename is checked against the crash trace.
    pub target_file: PathBuf,
    /// Violated obligation kind (adds `-fsanitize=unsigned-integer-overflow` when unsigned wrap).
    pub obligation_kind: ObligationKind,
    /// Preprocessor `-I` include directories forwarded to `clang`.
    pub include_dirs: Vec<PathBuf>,
    /// Preprocessor `-D` defines forwarded to `clang`.
    pub defines: Vec<String>,
    /// Hard wall-clock timeout for executing the compiled binary (default 2s).
    pub exec_timeout: Duration,
}

impl OracleConfig {
    /// Creates an [`OracleConfig`] with the default 2-second execution timeout.
    pub fn new(
        target_fn: impl Into<String>,
        target_file: impl Into<PathBuf>,
        obligation_kind: ObligationKind,
    ) -> Self {
        Self {
            target_fn: target_fn.into(),
            target_file: target_file.into(),
            obligation_kind,
            include_dirs: Vec::new(),
            defines: Vec::new(),
            exec_timeout: DEFAULT_EXEC_TIMEOUT,
        }
    }
}

/// Classifies `stderr` and process termination status into a [`SanitizerKind`], if a crash occurred.
pub fn detect_sanitizer_crash(
    stderr: &str,
    exit_code: Option<i32>,
    signal: Option<i32>,
) -> Option<SanitizerKind> {
    if stderr.contains("ERROR: AddressSanitizer") {
        return Some(SanitizerKind::AddressSanitizer);
    }
    if stderr.contains("runtime error:") {
        return Some(SanitizerKind::UndefinedBehaviorSanitizer);
    }
    if let Some(sig) = signal {
        match sig {
            11 => return Some(SanitizerKind::SigSegv),
            6 => return Some(SanitizerKind::SigAbrt),
            8 => return Some(SanitizerKind::SigFpe),
            _ => {}
        }
    }
    if stderr.contains("SIGSEGV") || stderr.contains("SEGV on unknown address") {
        return Some(SanitizerKind::SigSegv);
    }
    if stderr.contains("SIGABRT") {
        return Some(SanitizerKind::SigAbrt);
    }
    if stderr.contains("SIGFPE") {
        return Some(SanitizerKind::SigFpe);
    }
    // Exit codes 128 + signal on shells/subprocesses.
    match exit_code {
        Some(139) => Some(SanitizerKind::SigSegv),
        Some(134) => Some(SanitizerKind::SigAbrt),
        Some(136) => Some(SanitizerKind::SigFpe),
        _ => None,
    }
}

/// Enforces the **stack-match invariant**: returns `true` iff the sanitizer crash trace
/// references the target function or target source file from the violated obligation.
pub fn crash_matches_target(stderr: &str, target_fn: &str, target_file: &Path) -> bool {
    let target_basename = target_file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let mut fn_candidates: Vec<String> = vec![target_fn.to_string()];
    if target_fn == "main" {
        fn_candidates.push("probare_target_main".to_string());
    }

    // 1. Check stack frames (`#0 0x... in <fn> ...`).
    let mut saw_any_frame = false;
    for line in stderr.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') && trimmed.contains(" in ") {
            saw_any_frame = true;
            if let Some(after_in) = trimmed.split(" in ").nth(1) {
                let frame_fn = after_in.split_whitespace().next().unwrap_or("");
                if fn_candidates.iter().any(|c| frame_fn == c) {
                    return true;
                }
            }
            if !target_basename.is_empty() && trimmed.contains(&format!("{target_basename}:")) {
                return true;
            }
        }
    }

    // 2. Check UBSan/ASan diagnostic header (`<target_file>:<line>:<col>: runtime error: ...`)
    //    when symbolizer frames were unavailable or stripped.
    if !target_basename.is_empty() {
        for line in stderr.lines() {
            let trimmed = line.trim();
            if trimmed.contains("runtime error:")
                && trimmed.contains(&format!("{target_basename}:"))
            {
                // If stack frames were printed and NONE matched target_fn or target_basename,
                // keep the check strict when target_fn is not main.
                if !saw_any_frame || target_fn == "main" {
                    return true;
                }
            }
        }
    }

    false
}

/// Compiles `repro_c_path` with `clang -O0 -g -fsanitize=address,undefined -fno-sanitize-recover=all`,
/// executes under `timeout`, and enforces the stack-match invariant against any of `targets`
/// (`(func_name, source_file)` pairs) for multi-step composed regression traces.
pub fn validate_c_reproducer_multi_target(
    repro_c_path: &Path,
    targets: &[(String, PathBuf)],
    enable_unsigned_overflow: bool,
    include_dirs: &[PathBuf],
    defines: &[String],
    exec_timeout: Duration,
) -> ReproVerdict {
    if !repro_c_path.is_file() {
        return ReproVerdict::SpuriousOrUnmodeledEnv {
            reason: format!(
                "reproducer source '{}' does not exist",
                repro_c_path.display()
            ),
            stderr: String::new(),
        };
    }

    let bin_path = repro_c_path.with_extension("bin");

    let mut clang = Command::new("clang");
    clang.args([
        "-O0",
        "-g",
        "-fno-omit-frame-pointer",
        "-fsanitize=address,undefined",
        "-fno-sanitize-recover=all",
    ]);
    if enable_unsigned_overflow {
        clang.arg("-fsanitize=unsigned-integer-overflow");
    }
    for inc in include_dirs {
        clang.arg(format!("-I{}", inc.display()));
    }
    for def in defines {
        clang.arg(format!("-D{def}"));
    }
    clang.arg(repro_c_path);
    clang.arg("-lm");
    clang.arg("-o");
    clang.arg(&bin_path);
    clang.stdout(Stdio::piped()).stderr(Stdio::piped());

    let compile_out = match clang.output() {
        Ok(o) => o,
        Err(e) => {
            return ReproVerdict::SpuriousOrUnmodeledEnv {
                reason: format!("failed to spawn clang: {e}"),
                stderr: String::new(),
            };
        }
    };

    if !compile_out.status.success() {
        let stderr = String::from_utf8_lossy(&compile_out.stderr).into_owned();
        return ReproVerdict::SpuriousOrUnmodeledEnv {
            reason: format!(
                "clang compilation failed (exit {:?})",
                compile_out.status.code()
            ),
            stderr,
        };
    }

    let mut cmd = Command::new(&bin_path);
    cmd.env("ASAN_OPTIONS", "detect_leaks=0:halt_on_error=1:symbolize=1")
        .env("UBSAN_OPTIONS", "print_stacktrace=1:halt_on_error=1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_file(&bin_path);
            return ReproVerdict::SpuriousOrUnmodeledEnv {
                reason: format!("failed to execute compiled reproducer: {e}"),
                stderr: String::new(),
            };
        }
    };

    let stdout_handle = child.stdout.take().map(|mut s| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });
    let stderr_handle = child.stderr.take().map(|mut s| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });

    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= exec_timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };

    let _stdout = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let _ = fs::remove_file(&bin_path);

    if timed_out {
        return ReproVerdict::SpuriousOrUnmodeledEnv {
            reason: format!(
                "reproducer exceeded hard {} ms execution timeout",
                exec_timeout.as_millis()
            ),
            stderr,
        };
    }

    let exit_code = status.and_then(|s| s.code());
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.and_then(|s| s.signal())
    };
    #[cfg(not(unix))]
    let signal: Option<i32> = None;

    let Some(sanitizer_kind) = detect_sanitizer_crash(&stderr, exit_code, signal) else {
        return ReproVerdict::SpuriousOrUnmodeledEnv {
            reason: format!(
                "reproducer completed without sanitizer crash (exit={exit_code:?}, signal={signal:?})"
            ),
            stderr,
        };
    };

    let matched = targets
        .iter()
        .any(|(fn_name, src_file)| crash_matches_target(&stderr, fn_name, src_file));
    if !matched {
        return ReproVerdict::SpuriousOrUnmodeledEnv {
            reason: format!(
                "sanitizer crash ({}) stack trace did not match any target function in composed trace",
                sanitizer_kind.as_str()
            ),
            stderr,
        };
    }

    ReproVerdict::ConfirmedBug {
        repro_path: repro_c_path.to_path_buf(),
        crash_log: stderr,
        sanitizer_kind,
    }
}

/// Compiles `repro_c_path` with `clang -O0 -g -fsanitize=address,undefined -fno-sanitize-recover=all`
/// (plus `-fsanitize=unsigned-integer-overflow` for unsigned wrap), runs it with a hard timeout,
/// and validates the stack-matched sanitizer crash.
pub fn validate_c_reproducer(repro_c_path: &Path, config: &OracleConfig) -> ReproVerdict {
    validate_c_reproducer_multi_target(
        repro_c_path,
        &[(config.target_fn.clone(), config.target_file.clone())],
        config.obligation_kind.is_unsigned_overflow(),
        &config.include_dirs,
        &config.defines,
        config.exec_timeout,
    )
}
