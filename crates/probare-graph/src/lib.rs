//! Disk-backed deterministic inter-procedural call graph for prioritizing SMT verification budget
//! on public-API-entry-reachable paths toward trust-boundary sinks.
//!
//! Strictly `#![forbid(unsafe_code)]`, zero external dependencies, `BTreeMap`/`BTreeSet` only.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use probare_llvm::ir::{Inst, Module};

/// Errors produced while building, persisting, or querying a [`DiskCallGraph`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    /// Filesystem I/O failure.
    Io(String),
    /// Malformed on-disk call-graph index or adjacency record.
    CorruptIndex(String),
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "call graph I/O error: {msg}"),
            Self::CorruptIndex(msg) => write!(f, "corrupt call graph index: {msg}"),
        }
    }
}

impl std::error::Error for GraphError {}

impl From<std::io::Error> for GraphError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// Security and architectural classification tag attached to a call-graph symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BoundaryTag {
    /// Publicly exported API function (`pub fn`, non-`static` C symbol, `main`).
    PublicEntry,
    /// OS syscall, ioctl, hypercall, or network/packet handler entry surface.
    SyscallOrIoctl,
    /// Sensitive memory/buffer/copy/execution trust-boundary sink.
    TrustBoundarySink,
    /// Heap or slab allocator/deallocator sink (`malloc`, `calloc`, `free`, `kmalloc`, `kfree`).
    AllocSink,
    /// Cryptographic primitive or key-handling operation.
    CryptoSink,
    /// Lock acquisition or release primitive.
    LockOp,
    /// Private / helper function internal to a module.
    Internal,
}

impl BoundaryTag {
    /// Compact deterministic single-token serialization code.
    pub const fn code(self) -> &'static str {
        match self {
            Self::PublicEntry => "entry",
            Self::SyscallOrIoctl => "syscall",
            Self::TrustBoundarySink => "sink",
            Self::AllocSink => "alloc",
            Self::CryptoSink => "crypto",
            Self::LockOp => "lock",
            Self::Internal => "internal",
        }
    }

    /// Parses a serialized tag code back into [`BoundaryTag`].
    pub fn from_code(s: &str) -> Option<Self> {
        match s {
            "entry" => Some(Self::PublicEntry),
            "syscall" => Some(Self::SyscallOrIoctl),
            "sink" => Some(Self::TrustBoundarySink),
            "alloc" => Some(Self::AllocSink),
            "crypto" => Some(Self::CryptoSink),
            "lock" => Some(Self::LockOp),
            "internal" => Some(Self::Internal),
            _ => None,
        }
    }

    /// Returns `true` when this tag designates an external/public entry surface.
    pub const fn is_entry(self) -> bool {
        matches!(self, Self::PublicEntry | Self::SyscallOrIoctl)
    }

    /// Returns `true` when this tag designates a sensitive trust-boundary sink.
    pub const fn is_sink(self) -> bool {
        matches!(
            self,
            Self::TrustBoundarySink | Self::AllocSink | Self::CryptoSink
        )
    }
}

/// SMT budget priority tier assigned by entry-to-sink reachability analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PriorityTier {
    /// Entry-reachable symbol that can reach at least one trust-boundary sink.
    Critical,
    /// Entry-reachable symbol within 3 hops of a public API entry.
    High,
    /// Entry-reachable symbol deeper in the call graph.
    Medium,
    /// Internal symbol unreachable from any identified public entry point.
    Low,
}

impl PriorityTier {
    /// Numeric priority weight used to boost file scheduling in `probare-scan`.
    pub const fn score_bonus(self) -> u32 {
        match self {
            Self::Critical => 500,
            Self::High => 250,
            Self::Medium => 100,
            Self::Low => 0,
        }
    }
}

/// Ranked reachability entry emitted by [`DiskCallGraph::prioritize_entry_reachable`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReachableTarget {
    /// Symbol name.
    pub symbol: String,
    /// Defining file path (`""` for external declarations).
    pub file_path: String,
    /// Shortest hop distance from any public API entry point (`usize::MAX` if unreachable).
    pub entry_distance: usize,
    /// Whether this symbol transitively calls at least one trust-boundary sink.
    pub reaches_sink: bool,
    /// Deterministic set of reachable sink symbol names.
    pub reached_sinks: BTreeSet<String>,
    /// Assigned SMT budget priority tier.
    pub tier: PriorityTier,
}

/// Symbol metadata accumulated during call-graph construction before flushing to disk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SymbolNode {
    /// Symbol identifier.
    pub name: String,
    /// Defining source path.
    pub file_path: String,
    /// Classified boundary tags.
    pub tags: BTreeSet<BoundaryTag>,
    /// Direct callees invoked by this symbol.
    pub callees: BTreeSet<String>,
}

/// Classifies known trust-boundary, allocator, crypto, and lock sink symbols by name.
pub fn classify_symbol_tags(name: &str, is_public_api: bool) -> BTreeSet<BoundaryTag> {
    let mut tags = BTreeSet::new();
    let lower = name.to_ascii_lowercase();

    if is_public_api {
        tags.insert(BoundaryTag::PublicEntry);
    }

    if lower.contains("ioctl")
        || lower.contains("syscall")
        || lower.starts_with("sys_")
        || lower.starts_with("__x64_sys_")
        || lower.contains("hcall")
        || lower.contains("handle_vm")
        || lower.starts_with("recv")
        || lower == "main"
    {
        tags.insert(BoundaryTag::SyscallOrIoctl);
        tags.insert(BoundaryTag::PublicEntry);
    }

    if matches!(
        lower.as_str(),
        "memcpy"
            | "memmove"
            | "memset"
            | "bcopy"
            | "strcpy"
            | "strncpy"
            | "strcat"
            | "sprintf"
            | "snprintf"
            | "sscanf"
            | "gets"
            | "copyin"
            | "copyout"
            | "copyinstr"
            | "copy_from_user"
            | "copy_to_user"
            | "__copy_from_user"
            | "__copy_to_user"
            | "dma_map_single"
            | "from_raw_parts"
            | "from_raw_parts_mut"
            | "transmute"
    ) || lower.contains("copy_from_user")
        || lower.contains("copy_to_user")
        || lower.starts_with("copyin")
        || lower.starts_with("copyout")
        || lower.contains("llvm.memcpy")
        || lower.contains("llvm.memmove")
    {
        tags.insert(BoundaryTag::TrustBoundarySink);
    }

    if matches!(
        lower.as_str(),
        "malloc"
            | "calloc"
            | "realloc"
            | "free"
            | "kmalloc"
            | "kzalloc"
            | "kfree"
            | "kalloc"
            | "kalloc_data"
            | "kalloc_type"
            | "kfree_data"
            | "kfree_type"
            | "zalloc"
            | "zfree"
            | "vmalloc"
            | "vfree"
            | "kmem_cache_alloc"
            | "kmem_cache_free"
            | "dealloc"
    ) || lower.starts_with("kalloc_")
        || lower.starts_with("kfree_")
        || lower.starts_with("zalloc_")
        || lower.starts_with("zfree_")
    {
        tags.insert(BoundaryTag::AllocSink);
        tags.insert(BoundaryTag::TrustBoundarySink);
    }

    if lower.contains("aes")
        || lower.contains("sha256")
        || lower.contains("ed25519")
        || lower.contains("hmac")
        || lower.contains("mod_inv")
        || lower.contains("modinv")
        || lower.contains("scalar_mul")
        || lower.contains("decrypt")
        || lower.contains("encrypt")
        || lower.contains("verify_sig")
    {
        tags.insert(BoundaryTag::CryptoSink);
    }

    if lower.contains("mutex_lock")
        || lower.contains("mutex_unlock")
        || lower.contains("spin_lock")
        || lower.contains("spin_unlock")
        || lower.contains("rwlock")
        || lower.contains("pthread_mutex")
    {
        tags.insert(BoundaryTag::LockOp);
    }

    if tags.is_empty() {
        tags.insert(BoundaryTag::Internal);
    }
    tags
}

/// Streaming builder accumulating call-graph edges before serializing into a [`DiskCallGraph`].
#[derive(Clone, Debug, Default)]
pub struct CallGraphBuilder {
    nodes: BTreeMap<String, SymbolNode>,
}

impl CallGraphBuilder {
    /// Creates an empty call-graph builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a symbol definition and its direct callees.
    pub fn add_function(
        &mut self,
        name: &str,
        file_path: &str,
        is_public: bool,
        callees: BTreeSet<String>,
    ) {
        let tags = classify_symbol_tags(name, is_public);
        let entry = self
            .nodes
            .entry(name.to_string())
            .or_insert_with(|| SymbolNode {
                name: name.to_string(),
                file_path: file_path.to_string(),
                tags: BTreeSet::new(),
                callees: BTreeSet::new(),
            });
        if entry.file_path.is_empty() && !file_path.is_empty() {
            entry.file_path = file_path.to_string();
        }
        entry.tags.extend(tags);
        for callee in &callees {
            entry.callees.insert(callee.clone());
        }
        for callee in callees {
            let c_tags = classify_symbol_tags(&callee, false);
            let c_node = self
                .nodes
                .entry(callee.clone())
                .or_insert_with(|| SymbolNode {
                    name: callee,
                    file_path: String::new(),
                    tags: BTreeSet::new(),
                    callees: BTreeSet::new(),
                });
            c_node.tags.extend(c_tags);
        }
    }

    /// Extracts call edges and tags from a parsed `probare-llvm` IR [`Module`].
    pub fn ingest_llvm_module(&mut self, file_path: &str, module: &Module) {
        for func in &module.functions {
            let mut callees = BTreeSet::new();
            for block in &func.blocks {
                for inst in &block.insts {
                    if let Inst::Call { callee, .. } = inst {
                        callees.insert(callee.clone());
                    }
                }
            }
            let is_public = !func.name.starts_with("__") && !func.name.starts_with("llvm.");
            self.add_function(&func.name, file_path, is_public, callees);
        }
    }

    /// Zero-AST streaming line-by-line LLVM IR call-graph extractor (`O(1)` working memory).
    pub fn ingest_llvm_source_streaming(&mut self, file_path: &str, ir_src: &str) {
        let mut current: Option<(String, bool, BTreeSet<String>)> = None;

        for raw_line in ir_src.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            if line.starts_with("define ") {
                if let Some((fname, is_pub, calls)) = current.take() {
                    self.add_function(&fname, file_path, is_pub, calls);
                }
                if let Some(at_pos) = line.find('@') {
                    let after = &line[at_pos + 1..];
                    let fname: String = after
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '.' | '-'))
                        .collect();
                    if !fname.is_empty() {
                        let is_pub = !line.contains("internal ")
                            && !line.contains("private ")
                            && !fname.starts_with("__");
                        current = Some((fname, is_pub, BTreeSet::new()));
                    }
                }
            } else if line == "}" {
                if let Some((fname, is_pub, calls)) = current.take() {
                    self.add_function(&fname, file_path, is_pub, calls);
                }
            } else if let Some((_, _, ref mut calls)) = current {
                if line.contains("call ") {
                    if let Some(at_pos) = line.find('@') {
                        let after = &line[at_pos + 1..];
                        let callee: String = after
                            .chars()
                            .take_while(|c| {
                                c.is_ascii_alphanumeric() || matches!(*c, '_' | '.' | '-')
                            })
                            .collect();
                        if !callee.is_empty() {
                            calls.insert(callee);
                        }
                    }
                }
            }
        }
        if let Some((fname, is_pub, calls)) = current.take() {
            self.add_function(&fname, file_path, is_pub, calls);
        }
    }

    /// Lightweight deterministic scanner extracting functions and direct calls from C/C++ source.
    ///
    /// Handles single-line and multi-line K&R / BSD / XNU function definitions (where the return
    /// type, parameter list, and opening `{` span multiple lines) and strips block comments.
    pub fn ingest_c_source(&mut self, file_path: &str, source: &str) {
        let mut current_fn: Option<(String, bool, BTreeSet<String>)> = None;
        let mut pending_fn: Option<(String, bool)> = None;
        let mut prev_line_static = false;
        let mut in_block_comment = false;
        let mut brace_depth: i32 = 0;

        for raw_line in source.lines() {
            let cleaned = strip_c_comments(raw_line, &mut in_block_comment);
            let line = cleaned.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            if brace_depth == 0 {
                if let Some((fname, is_pub_hdr)) = detect_c_fn_header(line) {
                    let is_pub = is_pub_hdr && !prev_line_static;
                    prev_line_static = false;
                    if line.contains('{') {
                        pending_fn = None;
                        let delta = count_braces(line);
                        brace_depth += delta;
                        let mut calls = BTreeSet::new();
                        if let Some(brace_pos) = line.find('{') {
                            collect_call_idents(&line[brace_pos + 1..], &fname, &mut calls);
                        }
                        if brace_depth <= 0 {
                            self.add_function(&fname, file_path, is_pub, calls);
                            brace_depth = 0;
                        } else {
                            current_fn = Some((fname, is_pub, calls));
                        }
                        continue;
                    } else if !line.ends_with(';') {
                        pending_fn = Some((fname, is_pub));
                        continue;
                    } else {
                        pending_fn = None;
                        continue;
                    }
                } else if pending_fn.is_some() {
                    if line.contains('{') {
                        if let Some((fname, is_pub)) = pending_fn.take() {
                            let delta = count_braces(line);
                            brace_depth += delta;
                            let mut calls = BTreeSet::new();
                            if let Some(brace_pos) = line.find('{') {
                                collect_call_idents(&line[brace_pos + 1..], &fname, &mut calls);
                            }
                            if brace_depth <= 0 {
                                self.add_function(&fname, file_path, is_pub, calls);
                                brace_depth = 0;
                            } else {
                                current_fn = Some((fname, is_pub, calls));
                            }
                            prev_line_static = false;
                            continue;
                        }
                    } else if line.ends_with(';') {
                        pending_fn = None;
                        prev_line_static = false;
                        continue;
                    } else {
                        // Still inside multi-line parameter list of `pending_fn`.
                        continue;
                    }
                } else if line.ends_with(';') || line.contains('{') || line.contains('}') {
                    prev_line_static = false;
                } else if line.split_whitespace().any(|t| t == "static") {
                    prev_line_static = true;
                    continue;
                }
            } else if let Some((ref fname, _, ref mut calls)) = current_fn {
                collect_call_idents(line, fname, calls);
            }

            brace_depth += count_braces(line);
            if brace_depth <= 0 {
                brace_depth = 0;
                pending_fn = None;
                prev_line_static = false;
                if let Some((fname, is_pub, calls)) = current_fn.take() {
                    self.add_function(&fname, file_path, is_pub, calls);
                }
            }
        }
        if let Some((fname, is_pub, calls)) = current_fn.take() {
            self.add_function(&fname, file_path, is_pub, calls);
        }
    }

    /// Lightweight deterministic scanner extracting functions and direct calls from Rust source.
    pub fn ingest_rust_source(&mut self, file_path: &str, source: &str) {
        let mut current_fn: Option<(String, bool, BTreeSet<String>)> = None;
        let mut brace_depth: i32 = 0;

        for raw_line in source.lines() {
            let line = strip_line_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }

            if current_fn.is_none() {
                if let Some((fname, is_pub)) = detect_rust_fn_header(line) {
                    let delta = count_braces(line);
                    if delta > 0 {
                        brace_depth = delta;
                        let mut calls = BTreeSet::new();
                        collect_call_idents(line, &fname, &mut calls);
                        current_fn = Some((fname, is_pub, calls));
                        continue;
                    }
                }
            } else if let Some((ref fname, _, ref mut calls)) = current_fn {
                collect_call_idents(line, fname, calls);
                brace_depth += count_braces(line);
                if brace_depth <= 0 {
                    brace_depth = 0;
                    if let Some((f, is_pub, cs)) = current_fn.take() {
                        self.add_function(&f, file_path, is_pub, cs);
                    }
                }
            }
        }
        if let Some((fname, is_pub, calls)) = current_fn.take() {
            self.add_function(&fname, file_path, is_pub, calls);
        }
    }

    /// Persists the built graph into `dir/graph.dat` and `dir/graph.idx` and returns a
    /// compact handle [`DiskCallGraph`] that queries adjacency lists directly from disk.
    pub fn write_to_disk(&self, dir: &Path) -> Result<DiskCallGraph, GraphError> {
        fs::create_dir_all(dir)?;
        let dat_path = dir.join("graph.dat");
        let idx_path = dir.join("graph.idx");

        // Build reverse caller sets deterministically before writing compact on-disk records.
        let mut callers_map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (caller, node) in &self.nodes {
            for callee in &node.callees {
                callers_map
                    .entry(callee.clone())
                    .or_default()
                    .insert(caller.clone());
            }
        }

        let mut dat_w = BufWriter::new(File::create(&dat_path)?);
        let mut idx_w = BufWriter::new(File::create(&idx_path)?);
        let mut index = BTreeMap::new();
        let mut byte_offset: u64 = 0;

        for (sym, node) in &self.nodes {
            let callees_csv: String = node.callees.iter().cloned().collect::<Vec<_>>().join(",");
            let callers_csv: String = callers_map
                .get(sym)
                .map(|s| s.iter().cloned().collect::<Vec<_>>().join(","))
                .unwrap_or_default();
            let record = format!("{sym}\t{callees_csv}\t{callers_csv}\n");
            dat_w.write_all(record.as_bytes())?;

            let tags_csv: String = node
                .tags
                .iter()
                .map(|t| t.code())
                .collect::<Vec<_>>()
                .join(",");
            writeln!(
                idx_w,
                "{sym}\t{byte_offset}\t{}\t{tags_csv}",
                node.file_path
            )?;

            index.insert(
                sym.clone(),
                IndexEntry {
                    offset: byte_offset,
                    file_path: node.file_path.clone(),
                    tags: node.tags.clone(),
                },
            );
            byte_offset = byte_offset.saturating_add(record.len() as u64);
        }

        dat_w.flush()?;
        idx_w.flush()?;

        Ok(DiskCallGraph {
            dat_path,
            idx_path,
            index,
        })
    }
}

type AdjacencyRecord = (BTreeSet<String>, BTreeSet<String>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct IndexEntry {
    offset: u64,
    file_path: String,
    tags: BTreeSet<BoundaryTag>,
}

/// Compact disk-backed call graph storing full adjacency lists in `graph.dat` and retaining
/// only symbol offsets and boundary tags in memory.
#[derive(Clone, Debug)]
pub struct DiskCallGraph {
    dat_path: PathBuf,
    idx_path: PathBuf,
    index: BTreeMap<String, IndexEntry>,
}

impl DiskCallGraph {
    /// Opens an existing [`DiskCallGraph`] persisted in `dir`.
    pub fn open(dir: &Path) -> Result<Self, GraphError> {
        let dat_path = dir.join("graph.dat");
        let idx_path = dir.join("graph.idx");
        let file = File::open(&idx_path)?;
        let reader = BufReader::new(file);
        let mut index = BTreeMap::new();

        for line_res in reader.lines() {
            let line = line_res?;
            if line.trim().is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 4 {
                return Err(GraphError::CorruptIndex(format!(
                    "malformed index line: '{line}'"
                )));
            }
            let sym = parts[0].to_string();
            let offset = parts[1].parse::<u64>().map_err(|e| {
                GraphError::CorruptIndex(format!("invalid offset '{}': {e}", parts[1]))
            })?;
            let file_path = parts[2].to_string();
            let mut tags = BTreeSet::new();
            for code in parts[3].split(',').filter(|s| !s.is_empty()) {
                if let Some(t) = BoundaryTag::from_code(code) {
                    tags.insert(t);
                }
            }
            index.insert(
                sym,
                IndexEntry {
                    offset,
                    file_path,
                    tags,
                },
            );
        }

        Ok(Self {
            dat_path,
            idx_path,
            index,
        })
    }

    /// Path to the backing `graph.dat` adjacency store.
    pub fn dat_path(&self) -> &Path {
        &self.dat_path
    }

    /// Path to the backing `graph.idx` offset index.
    pub fn idx_path(&self) -> &Path {
        &self.idx_path
    }

    /// Number of indexed symbols.
    pub fn symbol_count(&self) -> usize {
        self.index.len()
    }

    /// Returns tags assigned to `sym`, if present.
    pub fn tags_of(&self, sym: &str) -> Option<&BTreeSet<BoundaryTag>> {
        self.index.get(sym).map(|e| &e.tags)
    }

    /// Returns all public API / syscall entry-point symbols in deterministic order.
    pub fn entry_points(&self) -> Vec<String> {
        self.index
            .iter()
            .filter(|(_, e)| e.tags.iter().any(|t| t.is_entry()))
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// Returns all trust-boundary / allocator / crypto sink symbols in deterministic order.
    pub fn trust_sinks(&self) -> Vec<String> {
        self.index
            .iter()
            .filter(|(_, e)| e.tags.iter().any(|t| t.is_sink()))
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// Lazily reads direct callees of `sym` by seeking to its offset in `graph.dat`.
    pub fn callees_of(&self, sym: &str) -> Result<BTreeSet<String>, GraphError> {
        let Some((callees, _)) = self.read_record(sym)? else {
            return Ok(BTreeSet::new());
        };
        Ok(callees)
    }

    /// Lazily reads direct callers of `sym` by seeking to its offset in `graph.dat`.
    pub fn callers_of(&self, sym: &str) -> Result<BTreeSet<String>, GraphError> {
        let Some((_, callers)) = self.read_record(sym)? else {
            return Ok(BTreeSet::new());
        };
        Ok(callers)
    }

    fn read_record(&self, sym: &str) -> Result<Option<AdjacencyRecord>, GraphError> {
        let Some(entry) = self.index.get(sym) else {
            return Ok(None);
        };
        let mut file = File::open(&self.dat_path)?;
        file.seek(SeekFrom::Start(entry.offset))?;
        let mut reader = BufReader::new(file);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let trimmed = line.trim_end_matches(['\n', '\r']);
        let parts: Vec<&str> = trimmed.split('\t').collect();
        if parts.len() < 3 {
            return Err(GraphError::CorruptIndex(format!(
                "corrupt graph.dat record for '{sym}'"
            )));
        }
        let callees: BTreeSet<String> = parts[1]
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let callers: BTreeSet<String> = parts[2]
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        Ok(Some((callees, callers)))
    }

    /// Runs deterministic forward BFS from public entry points and reverse BFS from
    /// trust-boundary sinks so deep SMT verification prioritizes entry-reachable sink paths.
    pub fn prioritize_entry_reachable(&self) -> Result<Vec<ReachableTarget>, GraphError> {
        let mut dist_from_entry: BTreeMap<String, usize> = BTreeMap::new();
        let mut queue: VecDeque<String> = VecDeque::new();

        for entry in self.entry_points() {
            dist_from_entry.insert(entry.clone(), 0);
            queue.push_back(entry);
        }

        while let Some(curr) = queue.pop_front() {
            let d = dist_from_entry.get(&curr).copied().unwrap_or(usize::MAX);
            for callee in self.callees_of(&curr)? {
                if !dist_from_entry.contains_key(&callee) {
                    dist_from_entry.insert(callee.clone(), d.saturating_add(1));
                    queue.push_back(callee);
                }
            }
        }

        // Reverse propagation from sinks to record which sinks each symbol can reach.
        let mut sinks_reachable: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut rev_q: VecDeque<(String, String)> = VecDeque::new();
        for sink in self.trust_sinks() {
            sinks_reachable
                .entry(sink.clone())
                .or_default()
                .insert(sink.clone());
            rev_q.push_back((sink.clone(), sink));
        }

        while let Some((node, sink_name)) = rev_q.pop_front() {
            for caller in self.callers_of(&node)? {
                let inserted = sinks_reachable
                    .entry(caller.clone())
                    .or_default()
                    .insert(sink_name.clone());
                if inserted {
                    rev_q.push_back((caller, sink_name.clone()));
                }
            }
        }

        let mut ranked = Vec::with_capacity(self.index.len());
        for (sym, meta) in &self.index {
            let entry_distance = dist_from_entry.get(sym).copied().unwrap_or(usize::MAX);
            let reached_sinks = sinks_reachable.remove(sym).unwrap_or_default();
            let reaches_sink = !reached_sinks.is_empty();
            let tier = if entry_distance != usize::MAX && reaches_sink {
                PriorityTier::Critical
            } else if entry_distance <= 3 {
                PriorityTier::High
            } else if entry_distance != usize::MAX {
                PriorityTier::Medium
            } else {
                PriorityTier::Low
            };
            ranked.push(ReachableTarget {
                symbol: sym.clone(),
                file_path: meta.file_path.clone(),
                entry_distance,
                reaches_sink,
                reached_sinks,
                tier,
            });
        }

        ranked.sort_by(|a, b| {
            a.tier
                .cmp(&b.tier)
                .then_with(|| a.entry_distance.cmp(&b.entry_distance))
                .then_with(|| a.symbol.cmp(&b.symbol))
        });

        Ok(ranked)
    }

    /// Aggregates symbol reachability priority bonuses back to defining file paths.
    pub fn file_priority_bonuses(&self) -> Result<BTreeMap<String, u32>, GraphError> {
        let ranked = self.prioritize_entry_reachable()?;
        let mut bonuses: BTreeMap<String, u32> = BTreeMap::new();
        for item in ranked {
            if item.file_path.is_empty() {
                continue;
            }
            let b = item.tier.score_bonus();
            let entry = bonuses.entry(item.file_path).or_insert(0);
            if b > *entry {
                *entry = b;
            }
        }
        Ok(bonuses)
    }
}

fn strip_line_comment(line: &str) -> &str {
    line.split("//").next().unwrap_or(line)
}

fn strip_c_comments(line: &str, in_block_comment: &mut bool) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    let mut in_str = false;
    let mut esc = false;

    while i < bytes.len() {
        if *in_block_comment {
            if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                *in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if in_str {
            let ch = line[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            break;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            *in_block_comment = true;
            i += 2;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or('\0');
        if ch == '"' {
            in_str = true;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn count_braces(line: &str) -> i32 {
    let mut delta = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for ch in line.chars() {
        if in_str {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn detect_c_fn_header(line: &str) -> Option<(String, bool)> {
    if line.ends_with(';') {
        return None;
    }
    let paren = line.find('(')?;
    let prefix = line[..paren].trim();
    if prefix.is_empty()
        || prefix.starts_with("if")
        || prefix.starts_with("for")
        || prefix.starts_with("while")
        || prefix.starts_with("switch")
        || prefix.starts_with("return")
    {
        return None;
    }
    let is_static = prefix.split_whitespace().any(|tok| tok == "static");
    let raw_tok = prefix.split_whitespace().last()?.trim_start_matches('*');
    // Support C++ qualified methods like `OSObject::release(...)` by keeping the valid identifier tail.
    let raw_name = raw_tok.rsplit("::").next().unwrap_or(raw_tok);
    if is_valid_ident(raw_name) && !is_keyword(raw_name) {
        Some((raw_name.to_string(), !is_static))
    } else {
        None
    }
}

fn detect_rust_fn_header(line: &str) -> Option<(String, bool)> {
    let fn_pos = line.find("fn ")?;
    let before = line[..fn_pos].trim();
    let is_pub = before.contains("pub");
    let after = &line[fn_pos + 3..];
    let name: String = after
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if is_valid_ident(&name) && !is_keyword(&name) {
        Some((name, is_pub))
    } else {
        None
    }
}

fn collect_call_idents(line: &str, self_name: &str, out: &mut BTreeSet<String>) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'(' && i > 0 {
            let mut end = i;
            while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            let mut start = end;
            while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_')
            {
                start -= 1;
            }
            if start < end {
                let ident = &line[start..end];
                if ident != self_name && is_valid_ident(ident) && !is_keyword(ident) {
                    out.insert(ident.to_string());
                }
            }
        }
        i += 1;
    }
}

fn is_valid_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "if" | "else"
            | "for"
            | "while"
            | "switch"
            | "case"
            | "return"
            | "sizeof"
            | "typeof"
            | "match"
            | "loop"
            | "fn"
            | "let"
            | "mut"
            | "pub"
            | "struct"
            | "enum"
            | "impl"
            | "Some"
            | "None"
            | "Ok"
            | "Err"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_disk_call_graph_entry_to_sink_prioritization() {
        let dir = std::env::temp_dir().join(format!("probare_graph_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let mut builder = CallGraphBuilder::new();
        let c_code = r#"
static void helper_copy(char *dst, const char *src, unsigned n) {
    memcpy(dst, src, n);
}

int ioctl_dispatch(char *dst, const char *src, unsigned n) {
    helper_copy(dst, src, n);
    return 0;
}

static int dead_internal(int x) {
    return x + 1;
}
"#;
        builder.ingest_c_source("drivers/net.c", c_code);
        let graph = match builder.write_to_disk(&dir) {
            Ok(g) => g,
            Err(e) => panic!("write_to_disk failed: {e}"),
        };
        assert!(graph.dat_path().is_file());
        assert!(graph.idx_path().is_file());

        let reopened = match DiskCallGraph::open(&dir) {
            Ok(g) => g,
            Err(e) => panic!("open failed: {e}"),
        };
        assert!(reopened.entry_points().contains(&"ioctl_dispatch".to_string()));
        assert!(reopened.trust_sinks().contains(&"memcpy".to_string()));

        let ranked = match reopened.prioritize_entry_reachable() {
            Ok(r) => r,
            Err(e) => panic!("prioritize failed: {e}"),
        };
        let ioctl_row = ranked.iter().find(|r| r.symbol == "ioctl_dispatch");
        let dead_row = ranked.iter().find(|r| r.symbol == "dead_internal");
        assert!(matches!(
            ioctl_row,
            Some(r) if r.tier == PriorityTier::Critical && r.reaches_sink && r.entry_distance == 0
        ));
        assert!(matches!(dead_row, Some(r) if r.tier == PriorityTier::Low));

        // Regression test: multi-line XNU/BSD C function definitions + block comments + Darwin sinks.
        let xnu_c = r#"
/*
 * Multi-line comment with fake_fn() { }
 */
static void
xnu_copy_helper(
    void *dst,
    const void *src,
    size_t len)
{
    copyin(src, dst, len);
}

kern_return_t
mach_msg_ioctl_entry(
    void *dst,
    const void *src,
    size_t len)
{
    xnu_copy_helper(dst, src, len);
    return 0;
}
"#;
        let mut xnu_builder = CallGraphBuilder::new();
        xnu_builder.ingest_c_source("osfmk/ipc/ipc_kmsg.c", xnu_c);
        let xnu_dir = dir.join("xnu_cg");
        let xnu_cg = match xnu_builder.write_to_disk(&xnu_dir) {
            Ok(g) => g,
            Err(e) => panic!("xnu write_to_disk failed: {e}"),
        };
        assert!(xnu_cg.entry_points().contains(&"mach_msg_ioctl_entry".to_string()));
        assert!(!xnu_cg.entry_points().contains(&"xnu_copy_helper".to_string()));
        assert!(xnu_cg.trust_sinks().contains(&"copyin".to_string()));
        let xnu_ranked = match xnu_cg.prioritize_entry_reachable() {
            Ok(r) => r,
            Err(e) => panic!("xnu prioritize failed: {e}"),
        };
        assert!(xnu_ranked.iter().any(|r| {
            r.symbol == "mach_msg_ioctl_entry"
                && r.tier == PriorityTier::Critical
                && r.reached_sinks.contains("copyin")
        }));

        let _ = fs::remove_dir_all(&dir);
    }
}
