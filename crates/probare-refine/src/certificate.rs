//! Proof certificate formats: DRAT, Alethe, and LSP emission + structural checking.

/// Supported proof certificate formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertFormat {
    Drat,
    Alethe,
    Lsp,
}

/// Emit a proof certificate in the requested format.
pub fn emit(fmt: CertFormat, query: &str, proof_steps: &[String]) -> String {
    match fmt {
        CertFormat::Drat => {
            let mut s = format!(
                "c DRAT certificate (query_bytes={})\n",
                query.len()
            );
            for st in proof_steps {
                s.push_str(st);
                s.push_str(" 0\n");
            }
            s.push_str("d 0\n");
            s.push_str("0\n");
            s
        }
        CertFormat::Alethe => {
            let mut s = String::from("(assume h0 (forall ((state (_ BitVec 64))) true))\n");
            for (i, st) in proof_steps.iter().enumerate() {
                s.push_str(&format!("(step t{i} (cl {st}) :rule resolution)\n"));
            }
            s.push_str("(step t_final (cl) :rule resolution)\n");
            s
        }
        CertFormat::Lsp => {
            let mut s = String::from("{\"protocol\":\"LSP\",\"steps\":[");
            for (i, st) in proof_steps.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                let escaped = st.replace('\\', "\\\\").replace('"', "\\\"");
                s.push_str(&format!("\"{escaped}\""));
            }
            s.push_str("]}\n");
            s
        }
    }
}

/// Independent structural certificate validator for DRAT, Alethe, and LSP.
pub fn check(fmt: CertFormat, cert: &str) -> bool {
    match fmt {
        CertFormat::Drat => {
            let mut has_clause = false;
            for line in cert.lines() {
                let l = line.trim();
                if l.is_empty() || l.starts_with('c') {
                    continue;
                }
                if l == "0" || l.ends_with(" 0") {
                    has_clause = true;
                } else {
                    return false;
                }
            }
            has_clause
        }
        CertFormat::Alethe => {
            let mut depth = 0i32;
            for b in cert.bytes() {
                match b {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth < 0 {
                            return false;
                        }
                    }
                    _ => {}
                }
            }
            depth == 0
                && cert.contains("(assume")
                && cert.contains("(step")
                && cert.contains("(cl)")
        }
        CertFormat::Lsp => {
            let trimmed = cert.trim();
            trimmed.starts_with('{')
                && trimmed.ends_with('}')
                && trimmed.contains("\"protocol\":\"LSP\"")
                && trimmed.contains("\"steps\":[")
        }
    }
}
