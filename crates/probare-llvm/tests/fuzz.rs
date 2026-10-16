//! Seeded fuzz: the parser must never panic (playbook T5 invariant I1).
//!
//! Feeds deterministic pseudo-random byte strings and random truncations of a
//! valid `.ll` file to `parse_module`, asserting it never panics. The parser
//! may return any `Result`, but a panic is a hard failure.

#![allow(missing_docs)]

use probare_llvm::parse_module;

/// A tiny deterministic LCG so the fuzz is reproducible across runs.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }
}

const SEED: u64 = 0x5eed_5eed_5eed_5eed;

/// Runs `parse_module` under `catch_unwind`, returning whether it panicked.
fn parses_without_panic(src: &str) -> bool {
    let r = std::panic::catch_unwind(|| {
        let _ = parse_module(src);
    });
    r.is_ok()
}

#[test]
// SPEC: T5.R018
fn random_bytes_never_panic() {
    let mut lcg = Lcg(SEED);
    // A spread of token kinds that exercise the tokenizer and parser paths.
    let alphabet: Vec<char> = "define(){}%,=!@#<>[]x.;:+-0123456789 \n\t\"abcXYZiwrfsudl\n"
        .chars()
        .collect();

    for _ in 0..5000 {
        let len = (lcg.next() % 256) as usize;
        let mut s = String::new();
        for _ in 0..len {
            let idx = (lcg.next() as usize) % alphabet.len();
            s.push(alphabet[idx]);
        }
        assert!(parses_without_panic(&s), "parser panicked on input: {s:?}");
    }
}

#[test]
// SPEC: T5.R018
fn truncations_never_panic() {
    // A valid subset module with branches and a phi.
    let valid = r#"define i32 @f(i32 %a, i32 %b) {
entry:
  %c = icmp slt i32 %a, %b
  br i1 %c, label %then, label %else
then:
  %r1 = add nsw i32 %a, 1
  br label %end
else:
  %r2 = sub i32 %b, 1
  br label %end
end:
  %r = phi i32 [ %r1, %then ], [ %r2, %else ]
  ret i32 %r
}
"#;

    // Every prefix and every suffix (byte-truncation).
    let bytes = valid.as_bytes();
    for i in 0..=bytes.len() {
        let prefix = String::from_utf8_lossy(&bytes[..i]).to_string();
        assert!(
            parses_without_panic(&prefix),
            "parser panicked on prefix of length {i}"
        );
        let suffix = String::from_utf8_lossy(&bytes[i..]).to_string();
        assert!(
            parses_without_panic(&suffix),
            "parser panicked on suffix from offset {i}"
        );
    }

    // Random single-character deletions.
    let mut lcg = Lcg(SEED.wrapping_add(1));
    for _ in 0..2000 {
        let nchars = valid.chars().count();
        if nchars == 0 {
            break;
        }
        let idx = (lcg.next() as usize) % nchars;
        let mut mutated = String::new();
        for (i, ch) in valid.chars().enumerate() {
            if i != idx {
                mutated.push(ch);
            }
        }
        assert!(
            parses_without_panic(&mutated),
            "parser panicked on mutated input"
        );
    }
}
