//! Environment assumptions (probare.assume.toml) parser and validation engine.
//!
//! SPEC: T10.R001..T10.R042

use std::collections::HashSet;

/// A single environment assumption entry from probare.assume.toml.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assumption {
    /// Unique identifier for the assumption (e.g. "A-001").
    pub id: String,
    /// Human-readable rationale or datasheet reference.
    pub reason: String,
    /// Target function name.
    pub function: String,
    /// Target parameter name.
    pub param: String,
    /// Optional minimum bound (inclusive).
    pub min: Option<i64>,
    /// Optional maximum bound (inclusive).
    pub max: Option<i64>,
    /// Optional buffer size model (points to N bytes).
    pub points_to_bytes: Option<u64>,
}

/// Errors occurring during assumption parsing or validation.
#[derive(Debug, PartialEq, Eq)]
pub enum AssumptionError {
    /// Syntax error parsing TOML content.
    ParseError(String),
    /// An assumption ID is repeated.
    DuplicateId(String),
    /// Rationale string is empty or whitespace-only.
    EmptyReason(String),
    /// Minimum bound strictly exceeds maximum bound.
    MinGreaterThanMax {
        /// ID of invalid assumption.
        id: String,
        /// Specified minimum bound.
        min: i64,
        /// Specified maximum bound.
        max: i64,
    },
    /// The conjoined assumptions are contradictory / vacuous.
    Vacuous {
        /// Function whose entry assumptions are unsatisfiable.
        function: String,
    },
    /// Target function or parameter not found.
    UnknownTarget {
        /// Function name.
        function: String,
        /// Parameter name.
        param: String,
    },
}

impl std::fmt::Display for AssumptionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ParseError(msg) => write!(f, "parse error: {msg}"),
            Self::DuplicateId(id) => write!(f, "duplicate assumption id: {id}"),
            Self::EmptyReason(id) => write!(f, "empty reason for assumption id: {id}"),
            Self::MinGreaterThanMax { id, min, max } => {
                write!(f, "assumption {id}: min ({min}) > max ({max})")
            }
            Self::Vacuous { function } => {
                write!(f, "assumption vacuous for function '{function}'")
            }
            Self::UnknownTarget { function, param } => {
                write!(
                    f,
                    "unknown target parameter '{param}' in function '{function}'"
                )
            }
        }
    }
}

impl std::error::Error for AssumptionError {}

/// Parse assumptions from TOML content without external dependencies.
///
/// SPEC: T10.R004..T10.R017
pub fn parse_assumptions(content: &str) -> Result<Vec<Assumption>, AssumptionError> {
    let mut assumptions = Vec::new();
    let mut current: Option<AssumptionBuilder> = None;

    for (line_idx, raw_line) in content.lines().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        // Strip inline comments
        let line = if let Some(idx) = trimmed.find('#') {
            trimmed[..idx].trim()
        } else {
            trimmed
        };

        if line == "[[assume]]" {
            if let Some(builder) = current.take() {
                assumptions.push(builder.finish(line_idx)?);
            }
            current = Some(AssumptionBuilder::default());
            continue;
        }

        if let Some(ref mut builder) = current {
            if let Some((key, val)) = line.split_once('=') {
                let key = key.trim();
                let val = val.trim();
                builder.set(key, val, line_idx)?;
            } else {
                return Err(AssumptionError::ParseError(format!(
                    "line {}: invalid key-value pair '{line}'",
                    line_idx + 1
                )));
            }
        } else {
            return Err(AssumptionError::ParseError(format!(
                "line {}: unexpected content before [[assume]] table",
                line_idx + 1
            )));
        }
    }

    if let Some(builder) = current.take() {
        assumptions.push(builder.finish(content.lines().count())?);
    }

    validate_assumptions(&assumptions)?;
    Ok(assumptions)
}

#[derive(Default)]
struct AssumptionBuilder {
    id: Option<String>,
    reason: Option<String>,
    function: Option<String>,
    param: Option<String>,
    min: Option<i64>,
    max: Option<i64>,
    points_to_bytes: Option<u64>,
}

impl AssumptionBuilder {
    fn set(&mut self, key: &str, val: &str, line: usize) -> Result<(), AssumptionError> {
        match key {
            "id" => self.id = Some(unquote(val, line)?),
            "reason" => self.reason = Some(unquote(val, line)?),
            "function" => self.function = Some(unquote(val, line)?),
            "param" => self.param = Some(unquote(val, line)?),
            "min" => {
                let n = val.parse::<i64>().map_err(|e| {
                    AssumptionError::ParseError(format!(
                        "line {}: invalid integer for min: {e}",
                        line + 1
                    ))
                })?;
                self.min = Some(n);
            }
            "max" => {
                let n = val.parse::<i64>().map_err(|e| {
                    AssumptionError::ParseError(format!(
                        "line {}: invalid integer for max: {e}",
                        line + 1
                    ))
                })?;
                self.max = Some(n);
            }
            "points_to_bytes" => {
                let n = val.parse::<u64>().map_err(|e| {
                    AssumptionError::ParseError(format!(
                        "line {}: invalid integer for points_to_bytes: {e}",
                        line + 1
                    ))
                })?;
                self.points_to_bytes = Some(n);
            }
            other => {
                return Err(AssumptionError::ParseError(format!(
                    "line {}: unrecognized key '{other}'",
                    line + 1
                )));
            }
        }
        Ok(())
    }

    fn finish(self, line: usize) -> Result<Assumption, AssumptionError> {
        let id = self.id.ok_or_else(|| {
            AssumptionError::ParseError(format!("line {}: missing required field 'id'", line + 1))
        })?;
        let reason = self.reason.ok_or_else(|| {
            AssumptionError::ParseError(format!(
                "line {}: missing required field 'reason'",
                line + 1
            ))
        })?;
        let function = self.function.ok_or_else(|| {
            AssumptionError::ParseError(format!(
                "line {}: missing required field 'function'",
                line + 1
            ))
        })?;
        let param = self.param.ok_or_else(|| {
            AssumptionError::ParseError(format!(
                "line {}: missing required field 'param'",
                line + 1
            ))
        })?;

        Ok(Assumption {
            id,
            reason,
            function,
            param,
            min: self.min,
            max: self.max,
            points_to_bytes: self.points_to_bytes,
        })
    }
}

fn unquote(s: &str, line: usize) -> Result<String, AssumptionError> {
    if (s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')) {
        if s.len() >= 2 {
            Ok(s[1..s.len() - 1].to_string())
        } else {
            Ok(String::new())
        }
    } else {
        Err(AssumptionError::ParseError(format!(
            "line {}: string value must be quoted, got '{s}'",
            line + 1
        )))
    }
}

/// Validate assumptions consistency and check for semantic invariants.
///
/// SPEC: T10.R020..T10.R021, T10.R040..T10.R041
pub fn validate_assumptions(assumptions: &[Assumption]) -> Result<(), AssumptionError> {
    let mut seen_ids = HashSet::new();

    for a in assumptions {
        // T10.R007: id required, unique
        if !seen_ids.insert(&a.id) {
            return Err(AssumptionError::DuplicateId(a.id.clone()));
        }

        // T10.R008: reason required, non-empty
        if a.reason.trim().is_empty() {
            return Err(AssumptionError::EmptyReason(a.id.clone()));
        }

        // T10.R020: min > max is invalid
        if let (Some(min), Some(max)) = (a.min, a.max) {
            let invalid = probare_core::mutant!(
                "M301",
                false, // buggy: inverted range check bypassed
                min > max
            );
            if invalid {
                return Err(AssumptionError::MinGreaterThanMax {
                    id: a.id.clone(),
                    min,
                    max,
                });
            }
        }
    }

    // Vacuity check for contradictory constraints on the same parameter
    for (i, a1) in assumptions.iter().enumerate() {
        for a2 in assumptions.iter().skip(i + 1) {
            if a1.function == a2.function && a1.param == a2.param {
                if let (Some(min1), Some(max2)) = (a1.min, a2.max) {
                    if min1 > max2 {
                        return Err(AssumptionError::Vacuous {
                            function: a1.function.clone(),
                        });
                    }
                }
                if let (Some(min2), Some(max1)) = (a2.min, a1.max) {
                    if min2 > max1 {
                        return Err(AssumptionError::Vacuous {
                            function: a1.function.clone(),
                        });
                    }
                }
            }
        }
    }

    Ok(())
}

/// Return sorted unique assumption IDs for a function.
///
/// SPEC: T10.R041
pub fn active_assumption_ids(assumptions: &[Assumption], function: &str) -> Vec<String> {
    let mut ids: Vec<String> = assumptions
        .iter()
        .filter(|a| a.function == function)
        .map(|a| a.id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_valid_assumptions() {
        let toml = r#"
[[assume]]
function = "test_func"
id = "A-001"
reason = "sensor range"
param = "temp"
min = -400
max = 1250

[[assume]]
function = "test_func"
id = "A-002"
reason = "buffer length"
param = "buf"
points_to_bytes = 64
"#;
        let list = match parse_assumptions(toml) {
            Ok(l) => l,
            Err(e) => panic!("parse error: {e}"),
        };
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "A-001");
        assert_eq!(list[0].min, Some(-400));
        assert_eq!(list[0].max, Some(1250));
        assert_eq!(list[1].points_to_bytes, Some(64));
    }

    #[test]
    fn test_duplicate_id_rejected() {
        let toml = r#"
[[assume]]
function = "f"
id = "A-001"
reason = "r1"
param = "x"

[[assume]]
function = "f"
id = "A-001"
reason = "r2"
param = "y"
"#;
        assert!(matches!(
            parse_assumptions(toml),
            Err(AssumptionError::DuplicateId(_))
        ));
    }

    #[test]
    fn test_empty_reason_rejected() {
        let toml = r#"
[[assume]]
function = "f"
id = "A-001"
reason = "   "
param = "x"
"#;
        assert!(matches!(
            parse_assumptions(toml),
            Err(AssumptionError::EmptyReason(_))
        ));
    }

    #[test]
    fn test_inverted_range_rejected() {
        let toml = r#"
[[assume]]
function = "f"
id = "A-001"
reason = "invalid bounds"
param = "x"
min = 100
max = 50
"#;
        assert!(matches!(
            parse_assumptions(toml),
            Err(AssumptionError::MinGreaterThanMax { .. })
        ));
    }
}
