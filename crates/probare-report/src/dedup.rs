//! Deterministic intra-run deduplication and optional `git fetch` upstream status verification.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

/// Resolves the current `HEAD` commit SHA in `repo_dir` (or `"untracked"` outside a git repo).
pub fn resolve_git_head_sha(repo_dir: &Path) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["rev-parse", "HEAD"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    match out {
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

    let mut target_ref = "HEAD".to_string();
    if cfg.enable_fetch {
        let fetch_out = Command::new("git")
            .arg("-C")
            .arg(&cfg.repo_dir)
            .args(["fetch", "--quiet", &cfg.remote, &cfg.branch])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output();
        if let Ok(o) = fetch_out {
            if o.status.success() {
                target_ref = "FETCH_HEAD".to_string();
            }
        }
    }

    let sha_out = Command::new("git")
        .arg("-C")
        .arg(&cfg.repo_dir)
        .args(["rev-parse", &target_ref])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();

    let head_sha = match sha_out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => {
            return DedupStatus::Unknown {
                reason: format!("not a git repository or ref '{target_ref}' unavailable"),
            };
        }
    };

    let clean_rel = rel_file_path.trim_start_matches("./");
    let show_spec = format!("{target_ref}:{clean_rel}");
    let show_out = Command::new("git")
        .arg("-C")
        .arg(&cfg.repo_dir)
        .args(["show", &show_spec])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();

    match show_out {
        Ok(o) if o.status.success() => {
            let upstream_bytes = &o.stdout;
            if let Some(exp_sha) = expected_file_sha256 {
                let upstream_sha = probare_core::sha256_hex(upstream_bytes);
                if upstream_sha != exp_sha {
                    let upstream_text = String::from_utf8_lossy(upstream_bytes);
                    if !function_name.is_empty() && !upstream_text.contains(function_name) {
                        return DedupStatus::ResolvedUpstream {
                            head_sha,
                            reason: format!(
                                "function '{function_name}' no longer exists in '{clean_rel}' at {target_ref}"
                            ),
                        };
                    }
                    return DedupStatus::ResolvedUpstream {
                        head_sha,
                        reason: format!(
                            "file '{clean_rel}' modified upstream ({upstream_sha} != {exp_sha})"
                        ),
                    };
                }
            } else {
                let upstream_text = String::from_utf8_lossy(upstream_bytes);
                if !function_name.is_empty() && !upstream_text.contains(function_name) {
                    return DedupStatus::ResolvedUpstream {
                        head_sha,
                        reason: format!(
                            "function '{function_name}' removed from '{clean_rel}' at {target_ref}"
                        ),
                    };
                }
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
        match map.get(&key) {
            Some(existing) if existing.confirmed_defect && !f.confirmed_defect => {}
            _ => {
                map.insert(key, f);
            }
        }
    }
    map.into_values().collect()
}
