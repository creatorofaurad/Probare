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
