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

    /// Converts this driver SolverAnswer into the canonical `probare_core::SolverResult`.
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
        if probare_core::mutant!("M62", true, false) {
            return SolverAnswer::Sat(Model::default());
        }
        if probare_core::mutant!("M102", true, false) {
            return SolverAnswer::Unsat;
        }
        return SolverAnswer::Timeout;
    }

    if exit_code != Some(0) {
        if probare_core::mutant!("M61", true, false) {
            // fall through and ignore non-zero exit code
        } else {
            return SolverAnswer::Crash;
        }
    }

    if probare_core::mutant!("M101", stdout.contains("unsat"), false) {
        return SolverAnswer::Unsat;
    }

    // Filter out comment lines and find meaningful tokens
    let cleaned_lines: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with(';'))
        .collect();

    if cleaned_lines.is_empty() {
        return SolverAnswer::Malformed;
    }

    // Find the first word token (e.g. "unsat", "sat", "unknown")
    let first_line = cleaned_lines[0];
    let first_word = first_line.split_whitespace().next().unwrap_or("");

    match first_word {
        "unsat" => {
            // An `unsat` first line followed by nothing else is Unsat,
            // and any other trailing output is Malformed.
            if cleaned_lines.len() == 1 && first_line == "unsat" {
                SolverAnswer::Unsat
            } else {
                SolverAnswer::Malformed
            }
        }
        "sat" => {
            // Find where model s-expression begins (first '(' after "sat")
            let full_text = cleaned_lines.join("\n");
            if let Some(sat_idx) = full_text.find("sat") {
                let rest = full_text[sat_idx + 3..].trim();
                if rest.is_empty() {
                    SolverAnswer::Sat(Model::default())
                } else if let Some(open_paren_idx) = rest.find('(') {
                    let model_str = &rest[open_paren_idx..];
                    match parse_model(model_str) {
                        Ok(model) => SolverAnswer::Sat(model),
                        Err(_) => SolverAnswer::Malformed,
                    }
                } else {
                    SolverAnswer::Malformed
                }
            } else {
                SolverAnswer::Malformed
            }
        }
        "unknown" => {
            if cleaned_lines.len() == 1 && first_line == "unknown" {
                SolverAnswer::Unknown
            } else {
                SolverAnswer::Malformed
            }
        }
        "timeout" => SolverAnswer::Timeout,
        _ => SolverAnswer::Malformed,
    }
}

/// Parsed outcome of a Craig interpolation solver invocation (OpenSMT or MathSAT5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InterpolationAnswer {
    /// The partitioned formula is UNSAT and the solver emitted an interpolant S-expression.
    UnsatWithInterpolant(String),
    /// The partitioned formula is UNSAT, but no interpolant S-expression followed.
    UnsatNoInterpolant,
    /// The partitioned formula is SAT (no Craig interpolant exists).
    Sat,
    /// Solver returned `unknown`.
    Unknown,
    /// Solver timed out.
    Timeout,
    /// Solver crashed or exited non-zero.
    Crash,
    /// Solver returned an `(error ...)` or unrecognized output.
    Malformed,
}

/// Parses stdout/exit status from a Craig interpolation query (`OpenSMT` or `MathSAT5`).
///
/// Expects `unsat` on the first non-comment line followed by an S-expression interpolant
/// (e.g. OpenSMT's `((<= 6 x))` or MathSAT5's `(<= 6 x)`).
pub fn parse_interpolation_answer(
    stdout: &str,
    _stderr: &str,
    exit_code: Option<i32>,
    is_timeout: bool,
) -> InterpolationAnswer {
    if is_timeout {
        return InterpolationAnswer::Timeout;
    }
    if exit_code != Some(0) {
        return InterpolationAnswer::Crash;
    }

    let cleaned_lines: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with(';'))
        .collect();

    if cleaned_lines.is_empty() {
        return InterpolationAnswer::Malformed;
    }

    if cleaned_lines.iter().any(|l| l.starts_with("(error")) {
        return InterpolationAnswer::Malformed;
    }

    let first_word = cleaned_lines[0].split_whitespace().next().unwrap_or("");
    match first_word {
        "unsat" => {
            if cleaned_lines.len() == 1 {
                InterpolationAnswer::UnsatNoInterpolant
            } else {
                let interp = cleaned_lines[1..].join("\n");
                let trimmed = interp.trim();
                if trimmed.is_empty() {
                    InterpolationAnswer::UnsatNoInterpolant
                } else {
                    InterpolationAnswer::UnsatWithInterpolant(trimmed.to_string())
                }
            }
        }
        "sat" => InterpolationAnswer::Sat,
        "unknown" => InterpolationAnswer::Unknown,
        "timeout" => InterpolationAnswer::Timeout,
        _ => InterpolationAnswer::Malformed,
    }
}
