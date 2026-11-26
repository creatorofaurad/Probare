//! Low-RAM streaming codebase ingestion, `compile_commands.json` normalization,
//! `/proc` `VmRSS` enforcement, crash-safe SHA-256 resume ledger, and recycled worker scheduling.
//!
//! Strictly `#![forbid(unsafe_code)]`, zero external dependencies, deterministic `BTreeMap`/`BTreeSet`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod cdb;
pub mod discover;
pub mod ledger;
pub mod rss_guard;

use std::fmt;

pub use cdb::{
    detect_missing_header, index_compile_commands, index_compile_commands_for_files,
    ingest_c_or_ll, normalize_flags_for_llvm, parse_compile_commands, split_shell_command,
    stream_compile_commands, CompileCommand, FlagProfile, IngestOutcome,
};
pub use discover::{
    compute_priority_score, discover_files, DiscoverConfig, FileDescriptor, Lang,
    DEFAULT_MAX_FILE_BYTES,
};
pub use ledger::{
    escape_json_str, hash_file_sha256, plan_worker_batches, FileStatus, Ledger, LedgerEntry,
    StreamFinding, StreamingFindingsWriter,
};
pub use rss_guard::{
    current_process_rss_kb, current_process_rss_mb, kill_process_group_sigkill,
    read_proc_vm_rss_kb, read_process_tree_rss_kb, run_guarded_command, should_recycle_worker,
    GuardedOutput, GuardedTermination, RecycleReason, RssLimits, DEFAULT_MAX_RAM_MB,
    WORKER_RECYCLE_BATCH,
};

/// Unified error type for `probare-scan`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanError {
    /// Filesystem or process I/O error.
    Io(String),
    /// Malformed `compile_commands.json` or ledger line.
    Parse(String),
    /// Invalid flag profile or configuration parameter.
    InvalidConfig(String),
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "scan I/O error: {msg}"),
            Self::Parse(msg) => write!(f, "scan parse error: {msg}"),
            Self::InvalidConfig(msg) => write!(f, "invalid scan configuration: {msg}"),
        }
    }
}

impl std::error::Error for ScanError {}

impl From<std::io::Error> for ScanError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}
