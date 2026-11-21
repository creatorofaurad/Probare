//! Terminal UI rendering for enterprise-grade verification output.

use comfy_table::presets::UTF8_FULL;
use comfy_table::{Attribute, Cell, Color, ContentArrangement, Table};
use console::{style, Style};
use indicatif::{ProgressBar, ProgressStyle};
use std::time::Duration;

/// Obligation result presentation struct for results table rendering.
pub struct ObligationView {
    pub label: String,
    pub kind: String,
    pub outcome_code: String,
    pub consensus: String,
}

/// Prints a modern, styled banner.
pub fn print_banner() {
    let cyan_style = Style::new().cyan().bold();
    let dim_style = Style::new().dim();

    println!();
    println!(
        "{}",
        cyan_style.apply_to("  ╭────────────────────────────────────────╮")
    );
    println!(
        "{}  {}  {}",
        cyan_style.apply_to("  │"),
        style("PROBARE v1.0.0").bold().white(),
        dim_style.apply_to("[ Deterministic SMT ]  │")
    );
    println!(
        "{}",
        cyan_style.apply_to("  ╰────────────────────────────────────────╯")
    );
    println!();
}

/// Creates and starts an animated CLI progress spinner.
pub fn create_spinner(initial_msg: &str) -> ProgressBar {
    let pb = ProgressBar::new_spinner();
    pb.set_style(
        ProgressStyle::default_spinner()
            .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"])
            .template("{spinner:.cyan} {msg}")
            .unwrap_or_else(|_| ProgressStyle::default_spinner()),
    );
    pb.set_message(initial_msg.to_string());
    pb.enable_steady_tick(Duration::from_millis(80));
    pb
}

/// Renders a structured results table for function obligations.
pub fn print_results_table(target_name: &str, obligations: &[ObligationView]) {
    println!();
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_content_arrangement(ContentArrangement::Dynamic);

    // Header
    table.set_header(vec![
        Cell::new("Obligation").add_attribute(Attribute::Bold),
        Cell::new("Outcome").add_attribute(Attribute::Bold),
        Cell::new("Solver Consensus").add_attribute(Attribute::Bold),
    ]);

    for ob in obligations {
        let outcome_cell = match ob.outcome_code.as_str() {
            "proved" => Cell::new("PROVED ✓")
                .fg(Color::Green)
                .add_attribute(Attribute::Bold),
            "unbounded_proved" => Cell::new("UNBOUNDED PROVED ✓ (∞)")
                .fg(Color::Green)
                .add_attribute(Attribute::Bold),
            "refuted" => Cell::new("REFUTED ✖")
                .fg(Color::Red)
                .add_attribute(Attribute::Bold),
            _ => Cell::new(format!("{} ?", ob.outcome_code.to_uppercase()))
                .fg(Color::Yellow)
                .add_attribute(Attribute::Bold),
        };

        table.add_row(vec![
            Cell::new(format!("{} ({})", ob.label, ob.kind)),
            outcome_cell,
            Cell::new(&ob.consensus),
        ]);
    }

    println!(
        "  {}",
        style(format!("Target: {}", target_name))
            .bold()
            .underlined()
    );
    println!("{table}");
    println!();
}

/// Renders the executive verdict summary.
pub fn print_verdict(
    overall_outcome: &str,
    duration_ms: u64,
    counter_example: Option<&str>,
    synthesized_inv: Option<&str>,
) {
    let duration_str = format!("{:.3}s", (duration_ms as f64) / 1000.0);

    match overall_outcome {
        "unbounded_proved" => {
            println!(
                "  {} {}",
                style("✓ Verdict:").bold().green(),
                style(format!(
                    "INDUCTIVE INVARIANT PROVED (Infinite Depth) ({duration_str})"
                ))
                .bold()
                .green()
            );
            if let Some(inv) = synthesized_inv {
                println!(
                    "    {} {}",
                    style("↳ Synthesized Invariant:").bold().cyan(),
                    style(inv).cyan()
                );
            }
        }
        "refuted" => {
            println!(
                "  {} {}",
                style("✖ Verdict:").bold().red(),
                style(format!("VULNERABILITY PROVED ({duration_str})"))
                    .bold()
                    .red()
            );
            if let Some(ce) = counter_example {
                println!(
                    "    {} {}",
                    style("↳").dim(),
                    style(format!("Counter-example: {ce}")).yellow()
                );
            }
        }
        "proved" => {
            println!(
                "  {} {}",
                style("✓ Verdict:").bold().green(),
                style(format!("MATHEMATICALLY SAFE ({duration_str})"))
                    .bold()
                    .green()
            );
        }
        other => {
            println!(
                "  {} {}",
                style("? Verdict:").bold().yellow(),
                style(format!("INCONCLUSIVE [{other}] ({duration_str})"))
                    .bold()
                    .yellow()
            );
        }
    }
    println!();
}
