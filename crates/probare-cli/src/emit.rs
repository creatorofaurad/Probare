//! Verification report formatting (JSON, SARIF) and SMT-LIB2 trace collection for `probare`.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

use probare_verdict::Outcome;

fn count_cfg_merge_blocks(func: &probare_llvm::ir::Function) -> usize {
    let mut indeg: HashMap<&str, usize> = HashMap::with_capacity(func.blocks.len());
    for b in &func.blocks {
        match b.insts.last() {
            Some(probare_llvm::ir::Inst::BrCond {
                true_label,
                false_label,
                ..
            }) => {
                *indeg.entry(true_label.as_str()).or_insert(0) += 1;
                *indeg.entry(false_label.as_str()).or_insert(0) += 1;
            }
            Some(probare_llvm::ir::Inst::BrUncond { dest }) => {
                *indeg.entry(dest.as_str()).or_insert(0) += 1;
            }
            _ => {}
        }
    }
    indeg.values().map(|&d| d.saturating_sub(1)).sum()
}

/// Lowers obligations from `module` to emit `smt_trace.smt2` and per-obligation records.
pub fn collect_smt_queries(
    module: &probare_llvm::Module,
    unwind_bound: u64,
    report: &probare_llvm::LlvmVerificationReport,
) -> (String, Vec<probare_evidence::SmtRecord>) {
    let mut outcome_by_label: HashMap<&str, &str> = HashMap::new();
    for f in &report.functions {
        for ob in &f.obligations {
            outcome_by_label.insert(ob.label.as_str(), ob.outcome.code());
        }
    }

    let summaries = probare_llvm::compute_summaries(module);
    let mut trace = String::new();
    let mut records = Vec::new();

    for func in &module.functions {
        let Ok(unrolled) = probare_llvm::accelerate_or_unroll_function(func, unwind_bound) else {
            continue;
        };
        if unrolled.blocks.len() >= probare_llvm::SUMMARY_BLOCK_THRESHOLD
            || count_cfg_merge_blocks(&unrolled) >= 4
        {
            if let Ok(bcfg) = probare_llvm::lower_function_blocks_compact(
                &unrolled,
                module,
                &unrolled.assumptions,
            ) {
                let slicer =
                    probare_llvm::TseitinSlicer::new(&bcfg.tseitin_defs, &bcfg.side_constraints);
                for lb in bcfg.blocks {
                    let blk_name = lb.name;
                    let blk_has_unwind = lb.has_unwind;
                    let blk_exit_pc = lb.exit_pc;
                    for ob in lb.obligations {
                        let mat = slicer.materialize_obligation(&ob);
                        let query = probare_smt::emit_query(&mat.hypotheses, &mat.goal);
                        let _ = writeln!(trace, "; obligation: {} ({})", mat.label, mat.kind);
                        trace.push_str(&query);
                        if !trace.ends_with('\n') {
                            trace.push('\n');
                        }
                        let outcome = outcome_by_label
                            .get(mat.label.as_str())
                            .copied()
                            .unwrap_or("unknown")
                            .to_string();
                        records.push(probare_evidence::SmtRecord {
                            label: mat.label,
                            content: query,
                            outcome,
                        });
                    }
                    if blk_has_unwind {
                        let mut unwind_hyps = Vec::new();
                        if blk_exit_pc != probare_ir::Formula::True {
                            unwind_hyps.push(blk_exit_pc);
                        }
                        let ob = probare_llvm::Obligation {
                            label: probare_llvm::labels::obligation_label(
                                &func.name, &blk_name, "unwind", "Unwind",
                            ),
                            kind: "Unwind".to_string(),
                            hypotheses: unwind_hyps,
                            goal: probare_ir::Formula::False,
                            dbg_id: None,
                            source_line: None,
                        };
                        let mat = slicer.materialize_obligation(&ob);
                        let query = probare_smt::emit_query(&mat.hypotheses, &mat.goal);
                        let _ = writeln!(trace, "; obligation: {} ({})", mat.label, mat.kind);
                        trace.push_str(&query);
                        if !trace.ends_with('\n') {
                            trace.push('\n');
                        }
                        let outcome = outcome_by_label
                            .get(mat.label.as_str())
                            .copied()
                            .unwrap_or("unknown")
                            .to_string();
                        records.push(probare_evidence::SmtRecord {
                            label: mat.label,
                            content: query,
                            outcome,
                        });
                    }
                }
            }
        } else {
            let obligations =
                probare_llvm::lower::lower_function_with_summaries(&unrolled, module, &summaries)
                    .map(|l| l.obligations)
                    .unwrap_or_default();
            for ob in obligations {
                let query = probare_smt::emit_query(&ob.hypotheses, &ob.goal);
                let _ = writeln!(trace, "; obligation: {} ({})", ob.label, ob.kind);
                trace.push_str(&query);
                if !trace.ends_with('\n') {
                    trace.push('\n');
                }
                let outcome = outcome_by_label
                    .get(ob.label.as_str())
                    .copied()
                    .unwrap_or("unknown")
                    .to_string();
                records.push(probare_evidence::SmtRecord {
                    label: ob.label,
                    content: query,
                    outcome,
                });
            }
        }
    }

    if trace.is_empty() {
        trace.push_str("; probare v1 smt trace (no obligations)\n");
    }
    (trace, records)
}

/// Converts an LLVM verification report into [`probare_report::ReportData`] for SARIF emission.
pub fn llvm_report_to_data(
    report: &probare_llvm::LlvmVerificationReport,
) -> probare_report::ReportData {
    let mut functions = Vec::new();
    let mut next_id: usize = 0;

    for f in &report.functions {
        let mut obligations = Vec::new();
        for ob in &f.obligations {
            let line = ob.source_line.unwrap_or(0) as usize;
            let reason = match &ob.outcome {
                Outcome::Unsupported { construct, .. } => Some(construct.clone()),
                Outcome::Unknown(r) => Some(format!("{r:?}")),
                Outcome::Error(r) => Some(format!("{r:?}")),
                _ if ob.source_line.is_some() => Some(format!("line {line}")),
                _ => Some(ob.kind.clone()),
            };
            obligations.push(probare_report::ObligationData {
                id: next_id,
                label: ob.label.clone(),
                span_start: line,
                span_end: line,
                outcome: ob.outcome.code().to_string(),
                reason,
                z3_answer: ob.z3_answer.clone(),
                cvc5_answer: ob.cvc5_answer.clone(),
                replay_result: ob.replay_result.clone(),
                solver_text: String::new(),
                model_json: None,
                solver_unsound_suspected: matches!(
                    ob.outcome,
                    Outcome::RefutedConfirmed {
                        solver_unsound_suspected: true
                    }
                ),
                replay_defaulted_params: Vec::new(),
            });
            next_id += 1;
        }
        functions.push(probare_report::FunctionData {
            name: f.name.clone(),
            outcome: f.outcome.code().to_string(),
            vacuous: false,
            obligations,
        });
    }

    let (z3_ver, z3_app) = probare_driver::get_solver_version_info(Path::new("z3"));
    let (cvc5_ver, cvc5_app) = probare_driver::get_solver_version_info(Path::new("cvc5"));
    probare_report::ReportData {
        spec_version: probare_core::SPEC_VERSION.to_string(),
        schema_version: probare_report::REPORT_SCHEMA_VERSION.to_string(),
        outcome: report.outcome.code().to_string(),
        reason: None,
        vacuous: false,
        solvers: vec![
            probare_report::SolverReportInfo {
                name: "z3".to_string(),
                version: z3_ver,
                approved: z3_app,
            },
            probare_report::SolverReportInfo {
                name: "cvc5".to_string(),
                version: cvc5_ver,
                approved: cvc5_app,
            },
        ],
        functions,
    }
}

/// Emits a schema v1 JSON report for an LLVM verification result.
pub fn llvm_report_json(report: &probare_llvm::LlvmVerificationReport) -> String {
    llvm_report_json_with_meta(report, None, None, None)
}

/// Emits a schema v1 JSON report optionally enriched with top-level `target`, `function`, and `outcome`.
pub fn llvm_report_json_with_meta(
    report: &probare_llvm::LlvmVerificationReport,
    target: Option<&str>,
    function: Option<&str>,
    outcome_override: Option<&str>,
) -> String {
    use probare_report::escape_json;
    let outcome = outcome_override.unwrap_or_else(|| report.outcome.code());
    let mut out = String::from("{\n");
    if let Some(t) = target {
        let _ = writeln!(out, "  \"target\": \"{}\",", escape_json(t));
    }
    if let Some(f) = function {
        let _ = writeln!(out, "  \"function\": \"{}\",", escape_json(f));
    }
    let _ = writeln!(out, "  \"schema_version\": \"1\",");
    let _ = writeln!(
        out,
        "  \"spec_version\": \"{}\",",
        escape_json(probare_core::SPEC_VERSION)
    );
    let _ = writeln!(out, "  \"outcome\": \"{}\",", escape_json(outcome));
    let _ = writeln!(
        out,
        "  \"replay_engine\": \"{}\",",
        escape_json(&report.replay_engine)
    );
    let _ = writeln!(out, "  \"unwind_bound\": {},", report.unwind_bound);
    out.push_str("  \"functions\": [\n");
    for (i, f) in report.functions.iter().enumerate() {
        out.push_str("    {\n");
        let _ = writeln!(out, "      \"name\": \"{}\",", escape_json(&f.name));
        let _ = writeln!(
            out,
            "      \"outcome\": \"{}\",",
            escape_json(f.outcome.code())
        );
        if let Some(k) = f.unwind_bound {
            let _ = writeln!(out, "      \"unwind_bound\": {k},");
        }
        if let Some(rk) = f.recommended_k {
            let _ = writeln!(out, "      \"recommended_k\": {rk},");
        }
        out.push_str("      \"obligations\": [\n");
        for (j, ob) in f.obligations.iter().enumerate() {
            out.push_str("        {\n");
            let _ = writeln!(out, "          \"label\": \"{}\",", escape_json(&ob.label));
            let _ = writeln!(out, "          \"kind\": \"{}\",", escape_json(&ob.kind));
            let _ = writeln!(
                out,
                "          \"outcome\": \"{}\",",
                escape_json(ob.outcome.code())
            );
            let _ = writeln!(
                out,
                "          \"z3_answer\": \"{}\",",
                escape_json(&ob.z3_answer)
            );
            let _ = writeln!(
                out,
                "          \"cvc5_answer\": \"{}\",",
                escape_json(&ob.cvc5_answer)
            );
            let _ = write!(
                out,
                "          \"replay_result\": \"{}\"",
                escape_json(&ob.replay_result)
            );
            if let Some(ref model) = ob.model {
                out.push_str(",\n          \"model\": {\n");
                for (idx, (var, val)) in model.bindings.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(",\n");
                    }
                    let val_str = match val {
                        probare_driver::ModelValue::BitVec { value, width } => {
                            let hex_w = ((*width + 3) / 4) as usize;
                            format!("\"#x{value:0hex_w$x}\"")
                        }
                        probare_driver::ModelValue::Bool(b) => b.to_string(),
                        _ => "\"unknown\"".to_string(),
                    };
                    let _ = write!(out, "            \"{}\": {}", escape_json(var), val_str);
                }
                out.push_str("\n          }\n");
            } else {
                out.push('\n');
            }
            out.push_str(if j + 1 < f.obligations.len() {
                "        },\n"
            } else {
                "        }\n"
            });
        }
        out.push_str("      ]\n");
        out.push_str(if i + 1 < report.functions.len() {
            "    },\n"
        } else {
            "    }\n"
        });
    }
    out.push_str("  ]\n}");
    out
}
