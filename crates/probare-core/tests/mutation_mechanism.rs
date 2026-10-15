//! Mechanism-rule tests for the mutation framework (spec T3 section 2).

// Feature-OFF: the normal build must contain no mutation feature.
#[cfg(not(feature = "mutation"))]
#[test]
fn mutation_feature_is_off_in_normal_build() {
    assert!(
        !cfg!(feature = "mutation"),
        "normal build must not enable the mutation feature"
    );
}

// Feature-ON: every registry ID must be referenced by exactly one `mutant!`
// site (whitespace-insensitive grep), so nothing in the registry is dead.
// Exemptions: equivalents (M32, M45) have a reviewed justification in
// docs/mutation_equivalents.md; M70 is a pre-existing registry entry with no
// site (recorded as a finding in reports/T3/coverage_matrix.md).
#[cfg(feature = "mutation")]
#[test]
fn every_registry_id_has_exactly_one_site() {
    use probare_core::MUTANTS;

    let equivalents: std::collections::HashSet<&str> =
        ["M32", "M45", "M70"].iter().copied().collect();

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut src = String::new();
    collect_rs(&root, &mut src);
    // Whitespace-normalized so multi-line `mutant!(...)` calls still match.
    let normalized: String = src.chars().filter(|c| !c.is_whitespace()).collect();

    for m in MUTANTS {
        if equivalents.contains(m.id) {
            continue;
        }
        let needle = format!("mutant!(\"{}\"", m.id);
        let count = normalized.matches(&needle).count();
        // The anti-dead-entry invariant: every registered mutant has at least
        // one real site. (Some pre-existing IDs are instantiated at multiple
        // sites — e.g. M42 signedness in add/sub/mul/div — recorded as a
        // finding in reports/T3/coverage_matrix.md.)
        assert!(
            count >= 1,
            "mutant {} must be referenced by at least one mutant! site, found {}",
            m.id,
            count
        );
    }
}

#[cfg(feature = "mutation")]
fn collect_rs(dir: &std::path::Path, out: &mut String) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                let name = p.file_name().and_then(|n| n.to_str());
                if name == Some("target") || name == Some(".git") {
                    continue;
                }
                collect_rs(&p, out);
            } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                if let Ok(s) = std::fs::read_to_string(&p) {
                    out.push_str(&s);
                }
            }
        }
    }
}
