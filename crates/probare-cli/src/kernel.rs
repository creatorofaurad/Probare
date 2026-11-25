//! Kernel verification subcommand (`probare kernel`):
//! extracts module DAG, verifies modules in parallel, and composes whole-kernel `.pch` v3.

/// Outcome summary of [`run_kernel`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelOut {
    /// Per-module `.pch` artifact paths.
    pub per_module: Vec<String>,
    /// Whole-kernel composed `.pch` artifact path.
    pub whole_kernel_pch: String,
    /// Total discovered modules in the tree.
    pub total: usize,
    /// Number of modules verified (invariant: `done == total`).
    pub done: usize,
}

/// Run modular whole-kernel verification on a source tree `root` under `policy`.
pub fn run_kernel(root: &str, policy: &str) -> KernelOut {
    let graph = probare_kernel::extract(root);
    let paths: Vec<String> = graph.modules.iter().map(|m| m.path.clone()).collect();
    let verdicts = probare_kernel::verify_module::verify_all(&paths, policy);
    let per_module: Vec<String> = verdicts.iter().map(|v| v.pch_path.clone()).collect();
    let contracts: Vec<probare_kernel::interface::InterfaceContract> = graph
        .modules
        .iter()
        .map(probare_kernel::interface::extract_contract)
        .collect();
    let whole = probare_kernel::compose::compose(&contracts);
    KernelOut {
        per_module,
        whole_kernel_pch: whole.pch_path,
        total: paths.len(),
        done: verdicts.len(),
    }
}
