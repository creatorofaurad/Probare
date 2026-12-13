//! Deterministic intra-run deduplication and optional `git fetch` upstream status verification.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::render::AuditFinding;

/// Configuration for optional upstream `git fetch` deduplication against upstream `HEAD`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DedupConfig {
    /// Local git repository root.
    pub repo_dir: PathBuf,
    /// Git remote name (default `"origin"`).
    pub remote: String,
    /// Upstream branch name (default `"HEAD"`).
    pub branch: String,
    /// Whether to execute `git fetch` before inspecting upstream `HEAD` (default `false` for offline safety).
    pub enable_fetch: bool,
}

impl DedupConfig {
    /// Creates an offline-safe [`DedupConfig`] targeting `repo_dir` without network fetch.
    pub fn offline(repo_dir: impl Into<PathBuf>) -> Self {
        Self {
            repo_dir: repo_dir.into(),
            remote: "origin".to_string(),
            branch: "HEAD".to_string(),
            enable_fetch: false,
        }
    }
}

/// Result of checking whether a finding is still active or already resolved at upstream `HEAD`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DedupStatus {
    /// Target file and function remain present at the inspected `HEAD` commit.
    ActiveAtHead {
        /// Resolved commit SHA.
        head_sha: String,
    },
    /// Target file was removed or the audited file/function changed upstream.
    ResolvedUpstream {
        /// Upstream commit SHA.
        head_sha: String,
        /// Explanation of why the finding appears resolved or superseded.
        reason: String,
    },
    /// Repository is not a git worktree or upstream ref could not be inspected.
    Unknown {
        /// Diagnostic note.
        reason: String,
    },
}

fn git_run(repo_dir: &Path, args: &[&str]) -> std::io::Result<Output> {
    Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
}

/// Resolves the current `HEAD` commit SHA in `repo_dir` (or `"untracked"` outside a git repo).
pub fn resolve_git_head_sha(repo_dir: &Path) -> String {
    match git_run(repo_dir, &["rev-parse", "HEAD"]) {
        Ok(o) if o.status.success() => {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if s.is_empty() {
                "untracked".to_string()
            } else {
                s
            }
        }
        _ => "untracked".to_string(),
    }
}

/// Checks whether a finding in `rel_file_path` / `function_name` is still active at upstream `HEAD`,
/// optionally executing `git fetch` first when `cfg.enable_fetch == true`.
pub fn check_upstream_dedup(
    rel_file_path: &str,
    function_name: &str,
    expected_file_sha256: Option<&str>,
    cfg: &DedupConfig,
) -> DedupStatus {
    if !cfg.repo_dir.exists() {
        return DedupStatus::Unknown {
            reason: format!("repo dir '{}' does not exist", cfg.repo_dir.display()),
        };
    }

    let mut target_ref = "HEAD";
    if cfg.enable_fetch
        && matches!(
            git_run(&cfg.repo_dir, &["fetch", "--quiet", &cfg.remote, &cfg.branch]),
            Ok(o) if o.status.success()
        )
    {
        target_ref = "FETCH_HEAD";
    }

    let head_sha = match git_run(&cfg.repo_dir, &["rev-parse", target_ref]) {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => {
            return DedupStatus::Unknown {
                reason: format!("not a git repository or ref '{target_ref}' unavailable"),
            };
        }
    };

    let clean_rel = rel_file_path.trim_start_matches("./");
    match git_run(
        &cfg.repo_dir,
        &["show", &format!("{target_ref}:{clean_rel}")],
    ) {
        Ok(o) if o.status.success() => {
            let upstream_text = String::from_utf8_lossy(&o.stdout);
            let missing_fn = !function_name.is_empty() && !upstream_text.contains(function_name);
            if let Some(exp_sha) = expected_file_sha256 {
                let upstream_sha = probare_core::sha256_hex(&o.stdout);
                if upstream_sha != exp_sha {
                    let reason = if missing_fn {
                        format!("function '{function_name}' no longer exists in '{clean_rel}' at {target_ref}")
                    } else {
                        format!(
                            "file '{clean_rel}' modified upstream ({upstream_sha} != {exp_sha})"
                        )
                    };
                    return DedupStatus::ResolvedUpstream { head_sha, reason };
                }
            } else if missing_fn {
                return DedupStatus::ResolvedUpstream {
                    head_sha,
                    reason: format!(
                        "function '{function_name}' removed from '{clean_rel}' at {target_ref}"
                    ),
                };
            }
            DedupStatus::ActiveAtHead { head_sha }
        }
        Ok(_) => DedupStatus::ResolvedUpstream {
            head_sha,
            reason: format!("file '{clean_rel}' absent at {target_ref}"),
        },
        Err(e) => DedupStatus::Unknown {
            reason: format!("failed running git show: {e}"),
        },
    }
}

/// Deterministically deduplicates findings by `(file_path, function_name, obligation_kind, line)`,
/// preferring sanitizer-confirmed defects over unconfirmed candidates.
pub fn deduplicate_findings(findings: Vec<AuditFinding>) -> Vec<AuditFinding> {
    let mut map: BTreeMap<(String, String, String, u32), AuditFinding> = BTreeMap::new();
    for f in findings {
        let key = (
            f.file_path.clone(),
            f.function_name.clone(),
            f.obligation_kind.clone(),
            f.line,
        );
        if !matches!(map.get(&key), Some(prev) if prev.confirmed_defect && !f.confirmed_defect) {
            map.insert(key, f);
        }
    }
    map.into_values().collect()
}
