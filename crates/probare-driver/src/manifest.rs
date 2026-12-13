//! Manifest of known-good, version-pinned solver binaries.
//!
//! Solvers not matching the approved version manifest (or custom `PROBARE_SOLVER_MANIFEST`
//! override, including optional binary SHA-256 verification) are refused.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;

use probare_core::sha256::Sha256;

/// Environment variable pointing to an optional custom solver manifest file.
///
/// Format: one entry per non-empty, non-`#` line as `solver_name|version_substring`
/// or `solver_name|version_substring|optional_sha256`. Fails closed on any read,
/// parse, or empty-manifest error.
pub const SOLVER_MANIFEST_ENV: &str = "PROBARE_SOLVER_MANIFEST";

/// Known-good list of approved solver versions as `(solver_name, version_substring)`.
///
/// Approves reproducible upstream Linux x86-64 CI/Docker releases alongside the
/// local host solvers (`z3 5.1.0`, `cvc5 1.4.2`).
pub const APPROVED_SOLVER_VERSIONS: &[(&str, &str)] = &[
    ("z3", "Z3 version 4.13.3"),
    ("z3", "Z3 version 4.13.4"),
    ("z3", "Z3 version 4.14."),
    ("z3", "Z3 version 5.1.0"),
    ("cvc5", "cvc5 1.2.0"),
    ("cvc5", "cvc5 1.2.1"),
    ("cvc5", "cvc5 1.4.2"),
];

/// A single approved solver rule parsed from a `PROBARE_SOLVER_MANIFEST` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestEntry {
    /// Logical solver name (e.g. `"z3"` or `"cvc5"`).
    pub solver_name: String,
    /// Required substring in `<solver> --version` output.
    pub version_substring: String,
    /// Optional 64-character lowercase SHA-256 hex digest of the executable.
    pub sha256: Option<String>,
}

/// Parses custom solver manifest lines (`solver_name|version_substring[|optional_sha256]`).
///
/// Blank lines and `#`-prefixed comments are ignored. Fails closed (`Err`) on any
/// malformed line or when zero entries are present.
pub fn parse_manifest_entries(contents: &str) -> Result<Vec<ManifestEntry>, String> {
    let mut entries = Vec::new();
    for (idx, raw) in contents.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if !matches!(parts.len(), 2 | 3) {
            return Err(format!("manifest line {} must have 2 or 3 fields", idx + 1));
        }
        let (solver_name, version_substring) = (parts[0].trim(), parts[1].trim());
        if solver_name.is_empty() || version_substring.is_empty() {
            return Err(format!(
                "manifest line {} has empty solver/version",
                idx + 1
            ));
        }
        let sha256 = match parts.get(2).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            None => None,
            Some(d) if d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()) => {
                Some(d.to_ascii_lowercase())
            }
            Some(d) => return Err(format!("manifest line {} invalid SHA-256: {d}", idx + 1)),
        };
        entries.push(ManifestEntry {
            solver_name: solver_name.to_string(),
            version_substring: version_substring.to_string(),
            sha256,
        });
    }
    if entries.is_empty() {
        return Err("solver manifest contains no approved entries".to_string());
    }
    Ok(entries)
}

fn load_manifest_file(path: &Path) -> Result<Vec<ManifestEntry>, String> {
    std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|s| parse_manifest_entries(&s))
}

/// Checks if a given solver and version string matches an arbitrary approved list.
pub fn is_version_approved_in(
    approved_list: &[(&str, &str)],
    solver_name: &str,
    version_output: &str,
) -> bool {
    approved_list
        .iter()
        .any(|(n, v)| !v.is_empty() && *n == solver_name && version_output.contains(v))
}

/// Checks if a given solver and version string matches the active manifest.
///
/// Respects [`SOLVER_MANIFEST_ENV`] when set (failing closed on unreadable/invalid files
/// and rejecting entries that require a binary SHA-256 since no binary path is provided).
pub fn is_version_approved(solver_name: &str, version_output: &str) -> bool {
    if let Some(manifest_path) = std::env::var_os(SOLVER_MANIFEST_ENV) {
        return load_manifest_file(Path::new(&manifest_path))
            .map(|entries| {
                entries.iter().any(|e| {
                    e.sha256.is_none()
                        && e.solver_name == solver_name
                        && version_output.contains(&e.version_substring)
                })
            })
            .unwrap_or(false);
    }
    is_version_approved_in(APPROVED_SOLVER_VERSIONS, solver_name, version_output)
}

/// Resolves a solver path either directly (if it contains a path separator) or via `PATH`.
pub fn resolve_executable_path(tool_path: &Path) -> Option<PathBuf> {
    if tool_path.is_absolute() || tool_path.components().count() > 1 {
        return is_executable_file(tool_path).then(|| tool_path.to_path_buf());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(tool_path))
        .find(|candidate| is_executable_file(candidate))
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|m| (m.permissions().mode() & 0o111) != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Computes the deterministic 64-character lowercase SHA-256 digest of a file on disk.
pub fn compute_file_sha256_hex(path: &Path) -> Result<String, std::io::Error> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SolverCheckStatus {
    Approved { version_line: String },
    Missing,
    Unapproved { version_line: Option<String> },
}

type VersionCacheMap = BTreeMap<(String, String), SolverCheckStatus>;
static VERSION_CACHE: Mutex<Option<VersionCacheMap>> = Mutex::new(None);

fn first_output_line(out: &Output) -> String {
    for stream in [&out.stdout, &out.stderr] {
        let text = String::from_utf8_lossy(stream);
        if let Some(line) = text.trim().lines().next().filter(|l| !l.is_empty()) {
            return line.to_string();
        }
    }
    String::new()
}

fn matches_custom_manifest(
    entries: &[ManifestEntry],
    solver_name: &str,
    version_output: &str,
    resolved: &Path,
) -> bool {
    let mut sha: Option<Option<String>> = None;
    for e in entries {
        if e.solver_name != solver_name || !version_output.contains(&e.version_substring) {
            continue;
        }
        match &e.sha256 {
            None => return true,
            Some(expected) => {
                let actual = sha.get_or_insert_with(|| compute_file_sha256_hex(resolved).ok());
                if actual.as_deref() == Some(expected.as_str()) {
                    return true;
                }
            }
        }
    }
    false
}

fn check_uncached(
    tool_path: &Path,
    solver_name: &str,
    override_path: Option<&Path>,
) -> SolverCheckStatus {
    let Some(resolved) = resolve_executable_path(tool_path) else {
        return SolverCheckStatus::Missing;
    };
    let ver_line = match Command::new(&resolved).arg("--version").output() {
        Ok(out) => first_output_line(&out),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return SolverCheckStatus::Missing,
        Err(_) => return SolverCheckStatus::Unapproved { version_line: None },
    };
    if ver_line.is_empty() {
        return SolverCheckStatus::Unapproved { version_line: None };
    }
    let approved = match override_path {
        Some(path) => load_manifest_file(path)
            .map(|entries| matches_custom_manifest(&entries, solver_name, &ver_line, &resolved))
            .unwrap_or(false),
        None => is_version_approved_in(APPROVED_SOLVER_VERSIONS, solver_name, &ver_line),
    };
    if approved {
        SolverCheckStatus::Approved {
            version_line: ver_line,
        }
    } else {
        SolverCheckStatus::Unapproved {
            version_line: Some(ver_line),
        }
    }
}

pub(crate) fn check_solver_binary(
    tool_path: &Path,
    logical_name: Option<&str>,
) -> SolverCheckStatus {
    let path_key = tool_path.to_string_lossy().to_string();
    let solver_name = logical_name.map(str::to_string).unwrap_or_else(|| {
        tool_path
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| path_key.clone())
    });
    if let Some(manifest_path) = std::env::var_os(SOLVER_MANIFEST_ENV) {
        return check_uncached(tool_path, &solver_name, Some(Path::new(&manifest_path)));
    }
    let key = (path_key, solver_name.clone());
    if let Some(cached) = VERSION_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(BTreeMap::new)
        .get(&key)
    {
        return cached.clone();
    }
    let status = check_uncached(tool_path, &solver_name, None);
    if !matches!(status, SolverCheckStatus::Missing) {
        VERSION_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(BTreeMap::new)
            .insert(key, status.clone());
    }
    status
}

/// Queries `<tool> --version` once per process (or live when `PROBARE_SOLVER_MANIFEST` is set),
/// checking it against the active manifest.
pub fn get_solver_version_info(tool_path: &Path) -> (Option<String>, bool) {
    match check_solver_binary(tool_path, None) {
        SolverCheckStatus::Approved { version_line } => (Some(version_line), true),
        SolverCheckStatus::Unapproved { version_line } => (version_line, false),
        SolverCheckStatus::Missing => (None, false),
    }
}
