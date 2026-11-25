//! Kernel module extraction from a C source tree into a dependency DAG.
//! Fully iterative (explicit stack, zero host recursion) to handle 40M-LoC trees safely.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use probare_c_frontend::{parse_c_source, ExternalDecl, PreprocConfig};

/// A kernel translation unit (one `.c` or `.h` module).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub path: String,
    pub exports: Vec<String>,
    pub structs: Vec<String>,
    pub globals: Vec<String>,
    pub includes: Vec<String>,
}

/// Module dependency DAG indexed by relative module path.
#[derive(Debug, Clone, Default)]
pub struct ModuleGraph {
    pub modules: Vec<Module>,
    pub edges: Vec<Vec<usize>>,
    pub index: HashMap<String, usize>,
}

/// Iteratively walks `root`, parses each `.c`/`.h` file, extracts `EXPORT_SYMBOL*`,
/// struct definitions, globals, and `#include` dependencies, and resolves DAG edges.
pub fn extract(root: &str) -> ModuleGraph {
    let mut g = ModuleGraph::default();
    let root_path = Path::new(root);
    if !root_path.exists() {
        return g;
    }

    let mut files: Vec<PathBuf> = Vec::new();
    if root_path.is_file() {
        files.push(root_path.to_path_buf());
    } else {
        let mut stack = vec![root_path.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut subdirs = Vec::new();
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if !name.starts_with('.') {
                        subdirs.push(p);
                    }
                } else if matches!(p.extension().and_then(|s| s.to_str()), Some("c" | "h")) {
                    files.push(p);
                }
            }
            subdirs.sort();
            for d in subdirs.into_iter().rev() {
                stack.push(d);
            }
        }
    }
    files.sort();

    let cfg = PreprocConfig::linux_x86_64();
    for f in files {
        let Ok(src) = fs::read_to_string(&f) else {
            continue;
        };
        let rel = f
            .strip_prefix(root_path)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        let module = extract_module_from_source(&rel, &src, &cfg);
        g.add(module);
    }
    g.resolve_edges();
    g
}

/// Extracts exports, structs, globals, and `#include` edges from a single C source file.
pub fn extract_module_from_source(path: &str, src: &str, cfg: &PreprocConfig) -> Module {
    let mut exports = BTreeSet::new();
    let mut structs = BTreeSet::new();
    let mut globals = BTreeSet::new();
    let mut includes = BTreeSet::new();

    // 1. Scan preprocessor directives and Linux EXPORT_SYMBOL* macros.
    for line in src.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("#include") {
            let r = rest.trim();
            if let Some(inner) = r.strip_prefix('"').and_then(|s| s.split('"').next()) {
                includes.insert(inner.to_string());
            } else if let Some(inner) = r.strip_prefix('<').and_then(|s| s.split('>').next()) {
                includes.insert(inner.to_string());
            }
        }
        for mac in ["EXPORT_SYMBOL_GPL(", "EXPORT_SYMBOL_NS(", "EXPORT_SYMBOL("] {
            if let Some(pos) = t.find(mac) {
                let after = &t[pos + mac.len()..];
                if let Some(end) = after.find([')', ',']) {
                    let sym = after[..end].trim();
                    if !sym.is_empty() {
                        exports.insert(sym.to_string());
                    }
                }
            }
        }
    }

    // 2. Parse with native C11/C17 frontend to extract AST structs, globals, and functions.
    if let Ok(tu) = parse_c_source(src, path, cfg) {
        for ext in &tu.items {
            match ext {
                ExternalDecl::FunctionDef(f) => {
                    if !matches!(f.spec.storage, Some(probare_c_frontend::StorageClass::Static)) {
                        exports.insert(f.name.clone());
                    }
                }
                ExternalDecl::Declaration(d) => {
                    if let probare_c_frontend::CType::Struct(rec) = &d.spec.base_type {
                        if let Some(tag) = &rec.tag {
                            structs.insert(tag.clone());
                        }
                    }
                    for init in &d.declarators {
                        globals.insert(init.name.clone());
                    }
                }
                ExternalDecl::StaticAssert { .. }
                | ExternalDecl::Pragma(_)
                | ExternalDecl::TopLevelAsm { .. }
                | ExternalDecl::Empty(_) => {}
            }
        }
    } else {
        // Fallback lightweight struct scanner if external kernel macros are unresolved.
        for line in src.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("struct ") {
                if let Some(name) = rest.split([' ', '{', ';']).next() {
                    if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                        structs.insert(name.to_string());
                    }
                }
            }
        }
    }

    Module {
        path: path.to_string(),
        exports: exports.into_iter().collect(),
        structs: structs.into_iter().collect(),
        globals: globals.into_iter().collect(),
        includes: includes.into_iter().collect(),
    }
}

impl ModuleGraph {
    /// Add a module to the graph.
    pub fn add(&mut self, m: Module) {
        let id = self.modules.len();
        self.index.insert(m.path.clone(), id);
        if let Some(base) = Path::new(&m.path).file_name().and_then(|s| s.to_str()) {
            self.index.entry(base.to_string()).or_insert(id);
        }
        self.modules.push(m);
        self.edges.push(Vec::new());
    }

    /// Resolve `#include` paths to module graph edges (`includer -> included`).
    pub fn resolve_edges(&mut self) {
        for i in 0..self.modules.len() {
            let inc = self.modules[i].includes.clone();
            for h in inc {
                let target = self.index.get(&h).copied().or_else(|| {
                    Path::new(&h)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .and_then(|b| self.index.get(b).copied())
                });
                if let Some(j) = target {
                    if j != i && !self.edges[i].contains(&j) {
                        self.edges[i].push(j);
                    }
                }
            }
        }
    }

    /// Iterative Kahn topological ordering for modular verification scheduling.
    pub fn topo_order(&self) -> Vec<usize> {
        let n = self.modules.len();
        let mut indeg = vec![0usize; n];
        for es in &self.edges {
            for &j in es {
                indeg[j] += 1;
            }
        }
        let mut q: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).rev().collect();
        let mut out = Vec::with_capacity(n);
        while let Some(v) = q.pop() {
            out.push(v);
            for &j in &self.edges[v] {
                indeg[j] -= 1;
                if indeg[j] == 0 {
                    q.push(j);
                }
            }
        }
        out
    }

    /// Returns indices of modules trapped in dependency cycles (empty iff valid DAG).
    pub fn cyclic_modules(&self) -> Vec<usize> {
        let order = self.topo_order();
        if order.len() == self.modules.len() {
            return Vec::new();
        }
        let visited: BTreeSet<usize> = order.into_iter().collect();
        (0..self.modules.len())
            .filter(|i| !visited.contains(i))
            .collect()
    }

    /// Computes a deterministic SHA-256 digest of the module DAG for `.pch` v3 sealing.
    pub fn dag_hash(&self) -> [u8; 32] {
        let mut h = probare_core::Sha256::new();
        h.update(&(self.modules.len() as u64).to_le_bytes());
        for (i, m) in self.modules.iter().enumerate() {
            h.update_framed(m.path.as_bytes());
            h.update(&(self.edges[i].len() as u64).to_le_bytes());
            for &dst in &self.edges[i] {
                h.update(&(dst as u64).to_le_bytes());
            }
        }
        h.finalize()
    }
}
