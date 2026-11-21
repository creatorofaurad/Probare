//! DRAT/LRAT Proof Checker Bridge for UNSAT Core Verification.

use std::fmt;
use std::path::Path;
use std::process::Command;

/// Errors that can occur when validating a DRAT/LRAT proof certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProofCheckError {
    /// Required external proof-checking tool (e.g. `drat-trim`) is not installed.
    Unsupported(&'static str),
    /// Missing or unreadable CNF/proof input file.
    Io(String),
    /// `drat-trim` executed and exited with an error.
    Failed(String),
}

impl fmt::Display for ProofCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProofCheckError::Unsupported(msg) => write!(f, "Unsupported({msg:?})"),
            ProofCheckError::Io(msg) => write!(f, "{msg}"),
            ProofCheckError::Failed(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ProofCheckError {}

/// Checks an UNSAT proof against a CNF file using `drat-trim`.
///
/// Never falls back to heuristic string matching: if `drat-trim` is absent from
/// `PATH`, returns `Err(ProofCheckError::Unsupported("drat-trim not available"))`.
pub fn verify_drat_proof(cnf_file: &Path, proof_file: &Path) -> Result<bool, ProofCheckError> {
    verify_drat_proof_with_binary("drat-trim", cnf_file, proof_file)
}

/// Checks an UNSAT proof against a CNF file using a configurable `drat-trim` binary name/path.
pub fn verify_drat_proof_with_binary(
    drat_trim_bin: &str,
    cnf_file: &Path,
    proof_file: &Path,
) -> Result<bool, ProofCheckError> {
    if !cnf_file.exists() {
        return Err(ProofCheckError::Io(format!(
            "CNF file not found: {}",
            cnf_file.display()
        )));
    }
    if !proof_file.exists() {
        return Err(ProofCheckError::Io(format!(
            "Proof file not found: {}",
            proof_file.display()
        )));
    }

    let output = match Command::new(drat_trim_bin)
        .arg(cnf_file)
        .arg(proof_file)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ProofCheckError::Unsupported("drat-trim not available"));
        }
        Err(e) => {
            return Err(ProofCheckError::Io(format!(
                "Failed to execute {drat_trim_bin}: {e}"
            )));
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        Ok(stdout.contains("s VERIFIED"))
    } else if stdout.contains("s NOT VERIFIED") {
        Ok(false)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(ProofCheckError::Failed(format!(
            "drat-trim exited with {}: {}",
            output.status,
            stderr.trim()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_absent_drat_trim_returns_unsupported_never_string_matches() {
        let dir = std::env::temp_dir().join(format!("probare_drat_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(std::fs::create_dir_all(&dir).is_ok());

        let cnf = dir.join("f.cnf");
        let prf = dir.join("f.drat");
        assert!(std::fs::write(&cnf, "p cnf 1 2\n1 0\n-1 0\n").is_ok());
        // Even if the file contains "proof" and " 0", missing drat-trim MUST fail closed!
        assert!(std::fs::write(&prf, "proof\n0\n").is_ok());

        let res = verify_drat_proof_with_binary("__nonexistent_drat_trim_bin__", &cnf, &prf);
        assert_eq!(
            res,
            Err(ProofCheckError::Unsupported("drat-trim not available"))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
