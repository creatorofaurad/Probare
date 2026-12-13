//! SMT-LIB 2 solver output parsing.

use crate::model::{parse_model, Model};

/// What the solver answered for the verification query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolverAnswer {
    /// Property holds (negated condition is unsatisfiable).
    Unsat,
    /// Counter-example found with extracted variable assignments.
    Sat(Model),
    /// Solver gave up (e.g. quantifiers, incomplete theory).
    Unknown,
    /// Execution timed out.
    Timeout,
    /// Solver crashed or terminated abnormally.
    Crash,
    /// Solver output could not be parsed or model is malformed.
    Malformed,
    /// Required solver executable is not found.
    Missing,
    /// Solver version does not match the approved manifest.
    UnapprovedVersion,
    /// Query exceeded `MAX_QUERY_BYTES` budget and was skipped without spawning a solver.
    SkippedQueryBudget,
}

impl SolverAnswer {
    /// Canonical diagnostic status label for reports and logs.
    pub const fn status_label(&self) -> &'static str {
        match self {
            Self::Unsat => "unsat",
            Self::Sat(_) => "sat",
            Self::Unknown => "unknown",
            Self::Timeout => "timeout",
            Self::Crash => "crash",
            Self::Malformed => "malformed",
            Self::Missing => "missing",
            Self::UnapprovedVersion => "unapproved_version",
            Self::SkippedQueryBudget => "skipped(query_budget)",
        }
    }

    /// Converts this driver [`SolverAnswer`] into the canonical `probare_core::SolverResult`.
    pub fn to_core(&self) -> probare_core::SolverResult {
        match self {
            Self::Unsat => probare_core::SolverResult::Unsat,
            Self::Sat(m) => {
                let raw_str = format!("{:?}", m.bindings);
                probare_core::SolverResult::Sat(probare_core::OpaqueModel::new(raw_str))
            }
            Self::Unknown | Self::SkippedQueryBudget => probare_core::SolverResult::Unknown,
            Self::Timeout => probare_core::SolverResult::Timeout,
            Self::Crash => probare_core::SolverResult::Crash,
            Self::Malformed => probare_core::SolverResult::Malformed,
            Self::Missing => probare_core::SolverResult::Missing,
            Self::UnapprovedVersion => probare_core::SolverResult::UnapprovedVersion,
        }
    }
}

/// Parses the standard output, standard error, exit code, and timeout status
/// from a solver invocation into a [`SolverAnswer`].
pub fn parse_answer(
    stdout: &str,
    _stderr: &str,
    exit_code: Option<i32>,
    is_timeout: bool,
) -> SolverAnswer {
    if is_timeout {
        return SolverAnswer::Timeout;
    }
    if exit_code != Some(0) {
        return SolverAnswer::Crash;
    }

    let cleaned_lines: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with(';'))
        .collect();
    let Some(&first_line) = cleaned_lines.first() else {
        return SolverAnswer::Malformed;
    };
    let first_word = first_line.split_whitespace().next().unwrap_or("");

    match first_word {
        "unsat" if cleaned_lines.len() == 1 && first_line == "unsat" => SolverAnswer::Unsat,
        "unknown" if cleaned_lines.len() == 1 && first_line == "unknown" => SolverAnswer::Unknown,
        "timeout" => SolverAnswer::Timeout,
        "sat" => {
            let full_text = cleaned_lines.join("\n");
            let rest = full_text.strip_prefix("sat").unwrap_or("").trim();
            if rest.is_empty() {
                SolverAnswer::Sat(Model::default())
            } else if let Some(open_paren_idx) = rest.find('(') {
                match parse_model(&rest[open_paren_idx..]) {
                    Ok(model) => SolverAnswer::Sat(model),
                    Err(_) => SolverAnswer::Malformed,
                }
            } else {
                SolverAnswer::Malformed
            }
        }
        _ => SolverAnswer::Malformed,
    }
}
