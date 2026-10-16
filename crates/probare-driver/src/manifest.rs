//! Manifest of known-good, approved solver versions.
//! Solvers not matching this list are refused.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

/// Known-good list of approved solver versions as (solver_name, version_substring).
pub const APPROVED_SOLVER_VERSIONS: &[(&str, &str)] = &[
    ("z3", "Z3 version 5.1.0 - 64 bit"),
    ("cvc5", "cvc5 1.4.2 [git 282d5e0 on branch HEAD]"),
];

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

type CachedVersionInfo = (Option<String>, bool);
type VersionCacheMap = HashMap<String, CachedVersionInfo>;

static VERSION_CACHE: Mutex<Option<VersionCacheMap>> = Mutex::new(None);

/// Queries `<tool> --version` once per process, checking it against the manifest.
pub fn get_solver_version_info(tool_path: &Path) -> (Option<String>, bool) {
    let key = tool_path.to_string_lossy().to_string();
    let mut guard = VERSION_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);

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
