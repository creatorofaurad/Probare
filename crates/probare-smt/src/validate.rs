//! S-expression syntax validation for emitted SMT-LIB 2 scripts.

/// Errors occurring during S-expression syntax validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationError {
    /// Unbalanced parentheses (depth became negative or did not return to 0).
    UnbalancedParentheses(String),
    /// Unclosed quoted symbol or string.
    UnclosedQuote(String),
    /// Malformed bit-vector literal syntax.
    MalformedBitVector(String),
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ValidationError::UnbalancedParentheses(msg) => {
                write!(f, "unbalanced parentheses: {msg}")
            }
            ValidationError::UnclosedQuote(msg) => write!(f, "unclosed quote: {msg}"),
            ValidationError::MalformedBitVector(msg) => {
                write!(f, "malformed bit-vector literal: {msg}")
            }
        }
    }
}

impl std::error::Error for ValidationError {}

/// Validates that an SMT-LIB 2 string has balanced parentheses and legal syntax.
pub fn validate_smtlib(script: &str) -> Result<(), ValidationError> {
    let mut depth: i64 = 0;
    let mut in_quote = false; // inside |...| symbol
    let mut chars = script.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quote {
            if c == '|' {
                in_quote = false;
            }
            continue;
        }

        match c {
            ';' => {
                // SMT-LIB comment: skip until newline
                for next_c in chars.by_ref() {
                    if next_c == '\n' {
                        break;
                    }
                }
            }
            '|' => {
                in_quote = true;
            }
            '(' => {
                depth += 1;
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err(ValidationError::UnbalancedParentheses(
                        "unexpected closing parenthesis ')'".into(),
                    ));
                }
            }
            _ => {}
        }
    }

    if in_quote {
        return Err(ValidationError::UnclosedQuote(
            "unclosed quoted symbol '|'".into(),
        ));
    }

    if depth != 0 {
        return Err(ValidationError::UnbalancedParentheses(format!(
            "unclosed opening parenthesis, remaining depth {depth}"
        )));
    }

    // Validate bit-vector literals: any occurrence of "bv" in indexed identifiers must be "(_ bv<N> <w>)"
    let mut idx = 0;
    while let Some(pos) = script[idx..].find("(_ bv") {
        let abs_pos = idx + pos;
        let rest = &script[abs_pos..];
        if let Some(close_idx) = rest.find(')') {
            let chunk = &rest[..=close_idx];
            // Format: "(_ bv[0-9]+ [0-9]+)"
            let parts: Vec<&str> = chunk
                .trim_start_matches("(_")
                .trim_end_matches(')')
                .split_whitespace()
                .collect();
            if parts.len() != 2
                || !parts[0].starts_with("bv")
                || parts[0][2..].parse::<u128>().is_err()
                || parts[1].parse::<u32>().is_err()
            {
                return Err(ValidationError::MalformedBitVector(chunk.to_string()));
            }
            idx = abs_pos + close_idx + 1;
        } else {
            return Err(ValidationError::UnbalancedParentheses(
                "unclosed (_ bv...".into(),
            ));
        }
    }

    Ok(())
}
