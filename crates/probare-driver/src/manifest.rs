//! Manifest of known-good, version-pinned and SHA-256-pinned solver binaries.
//! Solvers not matching the approved version and binary hash manifest are refused.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use probare_core::sha256::Sha256;

/// Environment variable pointing to an optional custom solver manifest file.
///
/// Format: one entry per non-empty, non-`#` line as `solver_name|version_substring`
/// or `solver_name|version_substring|optional_sha256`. Fails closed on any read,
/// parse, or empty-manifest error.
pub const SOLVER_MANIFEST_ENV: &str = "PROBARE_SOLVER_MANIFEST";

/// Known-good list of approved solver versions as `(solver_name, version_substring)`.
pub const APPROVED_SOLVER_VERSIONS: &[(&str, &str)] = &[
    ("z3", "Z3 version 4.13.3"),
    ("z3", "Z3 version 4.13.4"),
    ("z3", "Z3 version 4.14."),
    ("z3", "Z3 version 5.1.0 - 64 bit"),
    ("cvc5", "cvc5 1.2.0"),
    ("cvc5", "cvc5 1.2.1"),
    ("cvc5", "cvc5 1.4.2 [git 282d5e0 on branch HEAD]"),
    ("bitwuzla", "0.9.1"),
    ("yices-smt2", "Yices 2.7.0"),
    ("mathsat", "MathSAT5 version 5.6.8"),
    ("opensmt", ""),
];

/// Cryptographically pinned specification for a single Pantheon solver binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedSolverSpec {
    /// Logical solver name (e.g. `"z3"`, `"bitwuzla"`, `"opensmt"`, `"mathsat"`, `"yices-smt2"`).
    pub solver_name: &'static str,
    /// Expected executable file name.
    pub binary_name: &'static str,
    /// Expected version banner substring (`""` when the binary emits no `--version` string,
    /// in which case SHA-256 verification is mandatory).
    pub version_substring: &'static str,
    /// Expected 64-character lowercase hexadecimal SHA-256 of the binary (`""` if hash check disabled).
    pub expected_sha256: &'static str,
    /// Whether exact binary SHA-256 verification must pass for approval.
    pub require_sha256: bool,
}

/// Pinned specification for Z3 5.1.0 (Slot 0).
pub const PINNED_Z3: PinnedSolverSpec = PinnedSolverSpec {
    solver_name: "z3",
    binary_name: "z3",
    version_substring: "Z3 version 5.1.0 - 64 bit",
    expected_sha256: "b4e0b3483ce37817230b20d6cad48390eb6a3aefde1d93342ad6dc763f24bc23",
    require_sha256: true,
};

/// Pinned specification for cvc5 1.4.2 (Slot 1).
pub const PINNED_CVC5: PinnedSolverSpec = PinnedSolverSpec {
    solver_name: "cvc5",
    binary_name: "cvc5",
    version_substring: "cvc5 1.4.2 [git 282d5e0 on branch HEAD]",
    expected_sha256: "6aecddf466552b83bb5883756c7955e0c9d5ddcc6d7f45b48c2f6e06a741b102",
    require_sha256: true,
};

/// Pinned specification for Bitwuzla 0.9.1 (Slot 2).
pub const PINNED_BITWUZLA: PinnedSolverSpec = PinnedSolverSpec {
    solver_name: "bitwuzla",
    binary_name: "bitwuzla",
    version_substring: "0.9.1",
    expected_sha256: "d98164badcd34c12ccbbd9e5aab9373854bb187e79f99ccda4ec2aa9951c0eab",
    require_sha256: true,
};

/// Pinned specification for OpenSMT interpolator backend (Slot 3 local default).
///
/// Note: this OpenSMT build exits 0 with empty stdout on `--version`, so approval
/// relies strictly on exact binary SHA-256 pinning matching `trusted_hashes.json`.
pub const PINNED_OPENSMT: PinnedSolverSpec = PinnedSolverSpec {
    solver_name: "opensmt",
    binary_name: "opensmt",
    version_substring: "",
    expected_sha256: "9577d1dafeeb1435ebc94ea7ac48db43ba98c00c322d1c36dd2039af8ef53251",
    require_sha256: true,
};

/// Pinned specification for MathSAT5 5.6.8 interpolator backend (Slot 3 alternate).
pub const PINNED_MATHSAT5: PinnedSolverSpec = PinnedSolverSpec {
    solver_name: "mathsat",
    binary_name: "mathsat",
    version_substring: "MathSAT5 version 5.6.8",
    expected_sha256: "",
    require_sha256: false,
};

/// Pinned specification for Yices 2.7.0 (Slot 4).
pub const PINNED_YICES2: PinnedSolverSpec = PinnedSolverSpec {
    solver_name: "yices-smt2",
    binary_name: "yices-smt2",
    version_substring: "Yices 2.7.0",
    expected_sha256: "eab7efbff2a6f0cce2fcd2c25cb4a94e0e048c902d8ef9e6fd7d7989aa54c501",
    require_sha256: true,
};

/// Default 5-solver Pantheon pinned manifest for the local environment (with OpenSMT in Slot 3).
pub const PINNED_PANTHEON_LOCAL: [PinnedSolverSpec; 5] = [
    PINNED_Z3,
    PINNED_CVC5,
    PINNED_BITWUZLA,
    PINNED_OPENSMT,
    PINNED_YICES2,
];

/// Alternate 5-solver Pantheon pinned manifest using MathSAT5 5.6.8 in Slot 3.
pub const PINNED_PANTHEON_MATHSAT: [PinnedSolverSpec; 5] = [
    PINNED_Z3,
    PINNED_CVC5,
    PINNED_BITWUZLA,
    PINNED_MATHSAT5,
    PINNED_YICES2,
];

/// Outcome of verifying a solver binary's existence, version banner, and SHA-256 hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolverPinStatus {
    /// Solver binary exists, matches version banner, and matches pinned SHA-256 digest.
    Approved {
        /// Resolved executable path on disk.
        resolved_path: PathBuf,
        /// Observed `--version` first line (may be empty for OpenSMT).
        version_line: String,
        /// Observed 64-char hex SHA-256 digest of the binary.
        sha256: String,
    },
    /// Executable could not be located on disk or in `PATH`.
    Missing,
    /// Executable `--version` output did not match the approved manifest.
    UnapprovedVersion {
        /// Observed version line.
        actual_version: String,
    },
    /// Executable SHA-256 digest did not match the pinned hash.
    HashMismatch {
        /// Expected SHA-256 hex digest.
        expected: String,
        /// Actual SHA-256 hex digest computed from the executable file.
        actual: String,
    },
    /// I/O error while reading or inspecting the binary.
    IoError(String),
}

impl SolverPinStatus {
    /// Returns `true` iff this binary passed all version and hash checks.
    pub fn is_approved(&self) -> bool {
        matches!(self, Self::Approved { .. })
    }
}

/// Checks if a given solver and version string matches an arbitrary approved list.
pub fn is_version_approved_in(
    approved_list: &[(&str, &str)],
    solver_name: &str,
    version_output: &str,
) -> bool {
    if probare_core::mutant!("M60", true, false) {
        return true;
    }
    for (name, ver) in approved_list {
        let expected_sub = probare_core::mutant!("M103", "", *ver);
        if *name == solver_name && version_output.contains(expected_sub) {
            return true;
        }
    }
    false
}

/// Checks if a given solver and version string matches the approved manifest.
pub fn is_version_approved(solver_name: &str, version_output: &str) -> bool {
    is_version_approved_in(APPROVED_SOLVER_VERSIONS, solver_name, version_output)
}

/// Resolves a solver path either directly (if it contains a path separator) or via `PATH`.
pub fn resolve_executable_path(tool_path: &Path) -> Option<PathBuf> {
    if tool_path.components().count() > 1 {
        if is_executable_file(tool_path) {
            return Some(tool_path.to_path_buf());
        }
        return None;
    }

    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(tool_path);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = path.metadata() {
            return (meta.permissions().mode() & 0o111) != 0;
        }
        false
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

type CachedVersionInfo = (Option<String>, bool);
type VersionCacheMap = BTreeMap<String, CachedVersionInfo>;
type PinCacheMap = BTreeMap<(String, String, String, bool), SolverPinStatus>;

static VERSION_CACHE: Mutex<Option<VersionCacheMap>> = Mutex::new(None);
static PIN_CACHE: Mutex<Option<PinCacheMap>> = Mutex::new(None);

/// Queries `<tool> --version` once per process, checking it against the manifest.
pub fn get_solver_version_info(tool_path: &Path) -> (Option<String>, bool) {
    let key = tool_path.to_string_lossy().to_string();
    let mut guard = VERSION_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(BTreeMap::new);

    if let Some(cached) = map.get(&key) {
        return cached.clone();
    }

    let tool_name = tool_path
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| key.clone());

    let res = Command::new(tool_path).arg("--version").output();
    let info = match res {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let ver_line = if !stdout.is_empty() {
                stdout.lines().next().unwrap_or("").to_string()
            } else if !stderr.is_empty() {
                stderr.lines().next().unwrap_or("").to_string()
            } else {
                String::new()
            };

            if ver_line.is_empty() {
                (None, false)
            } else {
                let approved = is_version_approved(&tool_name, &ver_line);
                (Some(ver_line), approved)
            }
        }
        Err(_) => (None, false),
    };

    map.insert(key, info.clone());
    info
}

/// Verifies a solver executable against both its expected version banner and pinned SHA-256 digest.
///
/// Results are cached deterministically per process in a [`BTreeMap`] to avoid re-hashing large
/// solver binaries on every verification condition.
pub fn verify_pinned_solver(tool_path: &Path, spec: &PinnedSolverSpec) -> SolverPinStatus {
    let cache_key = (
        tool_path.to_string_lossy().to_string(),
        spec.version_substring.to_string(),
        spec.expected_sha256.to_string(),
        spec.require_sha256,
    );

    {
        let mut guard = PIN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(BTreeMap::new);
        if let Some(cached) = map.get(&cache_key) {
            return cached.clone();
        }
    }

    let status = verify_pinned_solver_uncached(tool_path, spec);

    {
        let mut guard = PIN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(BTreeMap::new);
        map.insert(cache_key, status.clone());
    }

    status
}

fn verify_pinned_solver_uncached(tool_path: &Path, spec: &PinnedSolverSpec) -> SolverPinStatus {
    let Some(resolved) = resolve_executable_path(tool_path) else {
        return SolverPinStatus::Missing;
    };

    let sha256 = match compute_file_sha256_hex(&resolved) {
        Ok(h) => h,
        Err(e) => return SolverPinStatus::IoError(e.to_string()),
    };

    if spec.require_sha256 && !spec.expected_sha256.is_empty() && sha256 != spec.expected_sha256 {
        return SolverPinStatus::HashMismatch {
            expected: spec.expected_sha256.to_string(),
            actual: sha256,
        };
    }

    let ver_line = match Command::new(&resolved).arg("--version").output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if !stdout.is_empty() {
                stdout.lines().next().unwrap_or("").to_string()
            } else if !stderr.is_empty() {
                stderr.lines().next().unwrap_or("").to_string()
            } else {
                String::new()
            }
        }
        Err(e) => return SolverPinStatus::IoError(e.to_string()),
    };

    if !spec.version_substring.is_empty() && !ver_line.contains(spec.version_substring) {
        return SolverPinStatus::UnapprovedVersion {
            actual_version: ver_line,
        };
    }

    SolverPinStatus::Approved {
        resolved_path: resolved,
        version_line: ver_line,
        sha256,
    }
}
