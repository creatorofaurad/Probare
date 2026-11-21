//! `probare.toml` configuration parser, CLI override merger, validator, and RAM auto-scaler.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// Exit code for all-proved targets.
pub const EXIT_PROVED: u8 = 0;
/// Exit code for replay-confirmed refuted targets.
pub const EXIT_REFUTED: u8 = 10;
/// Exit code for unknown / inconclusive targets.
pub const EXIT_UNKNOWN: u8 = 11;
/// Exit code for runtime / tool errors.
pub const EXIT_ERROR: u8 = 20;
/// Exit code for CLI / configuration usage errors.
pub const EXIT_USAGE: u8 = 64;

#[derive(Debug, Default, Deserialize)]
struct RawTomlRoot {
    #[serde(default)]
    fuzz: Option<RawFuzzSection>,
    #[serde(flatten)]
    flat: RawFuzzSection,
}

#[derive(Debug, Default, Clone, Deserialize)]
struct RawFuzzSection {
    k: Option<u32>,
    time: Option<u64>,
    map_parallel: Option<usize>,
    fuzz_cores: Option<usize>,
    ram_budget: Option<usize>,
    smt_memory_limit: Option<usize>,
    solvers: Option<Vec<String>>,
    asan: Option<bool>,
    avx512: Option<bool>,
    afl_path: Option<String>,
    mutator_path: Option<String>,
    signing_key: Option<String>,
}

/// Command-line flag overrides merged on top of `probare.toml` (CLI wins).
#[derive(Debug, Default, Clone)]
pub struct CliOverrides {
    /// Loop unrolling bound override (`--k`).
    pub k: Option<u32>,
    /// Fuzzing duration override in seconds (`--time`).
    pub time: Option<u64>,
    /// Map solver concurrency override (`--parallel`).
    pub map_parallel: Option<usize>,
    /// Parallel AFL++ worker count override (`--fuzz-cores`).
    pub fuzz_cores: Option<usize>,
    /// Host RAM budget in GiB (`--ram`).
    pub ram_budget: Option<usize>,
    /// Comma-parsed solver names (`--solvers`).
    pub solvers: Option<Vec<String>>,
    /// Disable AddressSanitizer (`--no-asan`).
    pub no_asan: bool,
    /// Enable AVX-512 replay fast path (`--avx512`).
    pub avx512: bool,
    /// Suppress progress logs (`--quiet`).
    pub quiet: bool,
    /// Emit verbose solver/IPC diagnostics (`--verbose`).
    pub verbose: bool,
    /// Custom `afl-fuzz` binary path.
    pub afl_path: Option<String>,
    /// Custom `libprobare_mutator.so` path.
    pub mutator_path: Option<String>,
}

/// Validated, concrete configuration governing `probare-fuzz` execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FuzzConfig {
    /// Target `.ll` or `.c` path.
    pub target_ll: String,
    /// Target function name.
    pub func_name: String,
    /// Compiled fuzz/sanitizer harness executable path.
    pub harness_binary: String,
    /// Loop unrolling bound `K` (`>= 1`).
    pub k: u32,
    /// Fuzzing campaign duration in seconds (`>= 60` in CLI mode).
    pub fuzz_time_secs: u64,
    /// Concurrent block-mapping solver workers (auto-scaled to fit `ram_budget`).
    pub map_parallel: usize,
    /// Number of parallel AFL++ instances (`>= 1`).
    pub fuzz_cores: usize,
    /// Total RAM budget in GiB (`>= 1`).
    pub ram_budget: usize,
    /// Per-solver memory limit in GiB (`>= 1`).
    pub smt_memory_limit: usize,
    /// Active SMT solver names (non-empty).
    pub solvers: Vec<String>,
    /// Compile harnesses with AddressSanitizer + UndefinedBehaviorSanitizer.
    pub asan: bool,
    /// Enable AVX-512 wide bit-vector replay acceleration.
    pub avx512: bool,
    /// Quiet output mode.
    pub quiet: bool,
    /// Verbose diagnostic output mode.
    pub verbose: bool,
    /// `afl-fuzz` binary name or path.
    pub afl_path: String,
    /// Whether `afl_path` was explicitly overridden on the CLI.
    pub explicit_afl: bool,
    /// Path to `libprobare_mutator.so`.
    pub mutator_path: String,
    /// Output directory path.
    pub output_dir: String,
    /// Optional C `-I` include directories.
    pub include_dirs: Vec<PathBuf>,
    /// Optional Ed25519 signing key file path or hex string.
    pub signing_key: Option<String>,
}

impl Default for FuzzConfig {
    fn default() -> Self {
        Self {
            target_ll: String::new(),
            func_name: String::new(),
            harness_binary: String::new(),
            k: 16,
            fuzz_time_secs: 60,
            map_parallel: 2,
            fuzz_cores: 1,
            ram_budget: 4,
            smt_memory_limit: 1,
            solvers: vec!["z3".to_string(), "cvc5".to_string()],
            asan: true,
            avx512: false,
            quiet: false,
            verbose: false,
            afl_path: "afl-fuzz".to_string(),
            explicit_afl: false,
            mutator_path: "crates/probare-fuzz/mutator/libprobare_mutator.so".to_string(),
            output_dir: "./fuzz_results".to_string(),
            include_dirs: Vec::new(),
            signing_key: None,
        }
    }
}

impl FuzzConfig {
    /// Loads configuration from `config_path` (if it exists), merges `cli` overrides,
    /// auto-scales `map_parallel` against `ram_budget`, and validates all invariants.
    pub fn load_and_merge(
        config_path: Option<&Path>,
        cli: &CliOverrides,
        enforce_min_cli_time: bool,
    ) -> Result<Self> {
        let mut cfg = Self::default();

        let resolved_toml = match config_path {
            Some(p) => {
                if !p.exists() {
                    bail!("configuration file '{}' does not exist", p.display());
                }
                Some(p.to_path_buf())
            }
            None => {
                let cwd_toml = PathBuf::from("probare.toml");
                if cwd_toml.is_file() {
                    Some(cwd_toml)
                } else {
                    None
                }
            }
        };

        if let Some(path) = resolved_toml {
            let text = fs::read_to_string(&path)
                .with_context(|| format!("failed reading '{}'", path.display()))?;
            cfg.apply_toml_str(&text)
                .with_context(|| format!("failed parsing '{}'", path.display()))?;
        }

        cfg.apply_cli(cli);
        cfg.auto_scale();
        cfg.validate(enforce_min_cli_time)?;
        Ok(cfg)
    }

    /// Parses and applies a `probare.toml` string onto `self`.
    pub fn apply_toml_str(&mut self, toml_text: &str) -> Result<()> {
        let parsed: RawTomlRoot =
            toml::from_str(toml_text).context("invalid TOML syntax in probare.toml")?;
        let sec = parsed.fuzz.unwrap_or(parsed.flat);

        if let Some(k) = sec.k {
            self.k = k;
        }
        if let Some(t) = sec.time {
            self.fuzz_time_secs = t;
        }
        if let Some(mp) = sec.map_parallel {
            self.map_parallel = mp;
        }
        if let Some(fc) = sec.fuzz_cores {
            self.fuzz_cores = fc;
        }
        if let Some(rb) = sec.ram_budget {
            self.ram_budget = rb;
        }
        if let Some(sm) = sec.smt_memory_limit {
            self.smt_memory_limit = sm;
        }
        if let Some(solvers) = sec.solvers {
            self.solvers = solvers;
        }
        if let Some(asan) = sec.asan {
            self.asan = asan;
        }
        if let Some(avx) = sec.avx512 {
            self.avx512 = avx;
        }
        if let Some(afl) = sec.afl_path {
            self.afl_path = afl;
        }
        if let Some(mutator) = sec.mutator_path {
            self.mutator_path = mutator;
        }
        if let Some(sk) = sec.signing_key {
            self.signing_key = Some(sk);
        }
        Ok(())
    }

    /// Applies command-line overrides (CLI takes precedence over `probare.toml`).
    pub fn apply_cli(&mut self, cli: &CliOverrides) {
        if let Some(k) = cli.k {
            self.k = k;
        }
        if let Some(t) = cli.time {
            self.fuzz_time_secs = t;
        }
        if let Some(mp) = cli.map_parallel {
            self.map_parallel = mp;
        }
        if let Some(fc) = cli.fuzz_cores {
            self.fuzz_cores = fc;
        }
        if let Some(rb) = cli.ram_budget {
            self.ram_budget = rb;
        }
        if let Some(ref s) = cli.solvers {
            self.solvers = s.clone();
        }
        if cli.no_asan {
            self.asan = false;
        }
        if cli.avx512 {
            self.avx512 = true;
        }
        if cli.quiet {
            self.quiet = true;
        }
        if cli.verbose {
            self.verbose = true;
        }
        if let Some(ref afl) = cli.afl_path {
            self.afl_path = afl.clone();
            self.explicit_afl = true;
        }
        if let Some(ref m) = cli.mutator_path {
            self.mutator_path = m.clone();
        }
        if let Ok(env_so) = std::env::var("PROBARE_MUTATOR_SO") {
            if cli.mutator_path.is_none() && !env_so.trim().is_empty() {
                self.mutator_path = env_so;
            }
        }
    }

    /// Auto-scales `map_parallel` downward whenever `ram_budget < map_parallel * smt_memory_limit`.
    pub fn auto_scale(&mut self) {
        let per_solver = self.smt_memory_limit.max(1);
        if self.map_parallel == 0 {
            self.map_parallel = 1;
        }
        if self.ram_budget > 0 && self.ram_budget < self.map_parallel.saturating_mul(per_solver) {
            let scaled = (self.ram_budget / per_solver).max(1);
            tracing::info!(
                ram_budget_gb = self.ram_budget,
                old_parallel = self.map_parallel,
                new_parallel = scaled,
                "auto-scaling map_parallel to stay within RAM budget"
            );
            self.map_parallel = scaled;
        }
    }

    /// Validates all configuration bounds (`k >= 1`, `fuzz_cores >= 1`, `ram_budget >= 1`,
    /// non-empty `solvers`, and `fuzz_time_secs >= 60` when `enforce_min_cli_time` is `true`).
    pub fn validate(&self, enforce_min_cli_time: bool) -> Result<()> {
        if self.k < 1 {
            bail!("invalid configuration: k must be >= 1 (got {})", self.k);
        }
        if self.fuzz_cores < 1 {
            bail!(
                "invalid configuration: fuzz_cores must be >= 1 (got {})",
                self.fuzz_cores
            );
        }
        if self.ram_budget < 1 {
            bail!(
                "invalid configuration: ram_budget must be >= 1 GB (got {})",
                self.ram_budget
            );
        }
        let clean_solvers: Vec<&str> = self
            .solvers
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if clean_solvers.is_empty() {
            bail!("invalid configuration: solvers list must be non-empty");
        }
        if enforce_min_cli_time && self.fuzz_time_secs < 60 {
            bail!(
                "invalid configuration: --time must be >= 60 seconds (got {})",
                self.fuzz_time_secs
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_toml_merge_autoscale_and_validation() -> Result<()> {
        let mut cfg = FuzzConfig::default();
        cfg.apply_toml_str(
            r#"
            [fuzz]
            k = 8
            time = 120
            map_parallel = 8
            fuzz_cores = 2
            ram_budget = 3
            smt_memory_limit = 1
            solvers = ["z3", "cvc5"]
            "#,
        )?;

        let cli = CliOverrides {
            k: Some(16),
            no_asan: true,
            ..CliOverrides::default()
        };
        cfg.apply_cli(&cli);
        cfg.auto_scale();
        cfg.validate(true)?;

        assert_eq!(cfg.k, 16, "CLI override must beat probare.toml");
        assert_eq!(
            cfg.map_parallel, 3,
            "map_parallel=8 must auto-scale down to ram_budget=3"
        );
        assert!(!cfg.asan);

        cfg.k = 0;
        assert!(cfg.validate(true).is_err());
        cfg.k = 4;
        cfg.fuzz_time_secs = 30;
        assert!(cfg.validate(true).is_err());
        assert!(cfg.validate(false).is_ok());
        Ok(())
    }
}
