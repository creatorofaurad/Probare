//! Iterative low-RAM directory walker emitting compact source descriptors.
//!
//! Avoids recursion (immune to deep directory stack overflow) and keeps only compact
//! [`FileDescriptor`] metadata (~48-byte struct + path string) in memory during discovery.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::ScanError;

/// Default maximum source file size indexed during repository discovery (8 MiB).
pub const DEFAULT_MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Supported source/IR language classifications for streaming ingestion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lang {
    /// C translation unit (`.c`).
    C,
    /// C++ translation unit (`.cpp`, `.cc`, `.cxx`).
    Cpp,
    /// C/C++ header file (`.h`, `.hpp`).
    Header,
    /// Rust source file (`.rs`).
    Rust,
    /// Textual LLVM IR module (`.ll`).
    LlvmIr,
}

impl Lang {
    /// Infers [`Lang`] from a file extension, returning `None` for unsupported file types.
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "c" => Some(Self::C),
            "cpp" | "cc" | "cxx" => Some(Self::Cpp),
            "h" | "hpp" => Some(Self::Header),
            "rs" => Some(Self::Rust),
            "ll" => Some(Self::LlvmIr),
            _ => None,
        }
    }

    /// Canonical lowercase identifier for ledger and report serialization.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::Header => "h",
            Self::Rust => "rust",
            Self::LlvmIr => "llvm-ir",
        }
    }
}

/// Compact source file descriptor stored during streaming repository discovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDescriptor {
    /// Canonical or workspace-relative file path.
    pub path: PathBuf,
    /// File size in bytes.
    pub size_bytes: u64,
    /// Detected source language.
    pub lang: Lang,
    /// Deterministic verification priority score (higher = verified earlier).
    pub priority_score: u32,
}

/// Configuration controlling iterative directory discovery.
#[derive(Clone, Debug)]
pub struct DiscoverConfig {
    /// Maximum single-file byte size accepted for ingestion.
    pub max_file_bytes: u64,
    /// Whether to include `.h` header files in discovered descriptors (default `false`).
    pub include_headers: bool,
    /// Directory basenames pruned unconditionally during traversal.
    pub excluded_dirs: BTreeSet<String>,
}

impl Default for DiscoverConfig {
    fn default() -> Self {
        let mut excluded_dirs = BTreeSet::new();
        for dir in [
            ".git",
            ".hg",
            ".svn",
            "target",
            "build",
            "out",
            "node_modules",
            ".cargo",
            "__pycache__",
            ".venv",
            "venv",
            "vendor",
            "third_party",
            "targets",
        ] {
            excluded_dirs.insert(dir.to_string());
        }
        Self {
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            include_headers: false,
            excluded_dirs,
        }
    }
}

/// Computes a deterministic verification priority score from path tokens, language, and size.
pub fn compute_priority_score(path: &Path, lang: Lang, size_bytes: u64) -> u32 {
    let mut score: u32 = match lang {
        Lang::LlvmIr => 400,
        Lang::C | Lang::Cpp => 350,
        Lang::Rust => 300,
        Lang::Header => 100,
    };

    let lower = path.to_string_lossy().to_ascii_lowercase();
    for (kw, bonus) in [
        ("crypto", 120u32),
        ("auth", 100),
        ("parse", 90),
        ("parser", 90),
        ("ioctl", 110),
        ("syscall", 110),
        ("hcall", 110),
        ("kvm", 100),
        ("vmx", 100),
        ("net", 80),
        ("packet", 85),
        ("alloc", 85),
        ("slab", 85),
        ("heap", 85),
        ("mem", 60),
        ("driver", 75),
        ("kernel", 75),
        ("verify", 70),
        ("solver", 60),
        ("unsafe", 80),
        ("ffi", 80),
        ("main", 40),
        ("lib", 30),
    ] {
        if lower.contains(kw) {
            score = score.saturating_add(bonus);
        }
    }

    // Prefer smaller, tractable translation units slightly over multi-megabyte generated files.
    if size_bytes <= 32 * 1024 {
        score = score.saturating_add(30);
    } else if size_bytes > 512 * 1024 {
        score = score.saturating_sub(40);
    }

    // Deprioritize pure test/example harnesses relative to production code.
    if lower.contains("/tests/") || lower.contains("/examples/") || lower.contains("/benches/") {
        score = score.saturating_sub(80);
    }

    score
}

/// Iteratively walks `root` (file or directory) and returns deterministically ordered
/// compact [`FileDescriptor`] records sorted by descending `priority_score`, tie-broken by path.
pub fn discover_files(
    root: &Path,
    config: &DiscoverConfig,
) -> Result<Vec<FileDescriptor>, ScanError> {
    if !root.exists() {
        return Err(ScanError::Io(format!(
            "target path '{}' does not exist",
            root.display()
        )));
    }

    let mut out = Vec::new();
    if root.is_file() {
        if let Some(desc) = inspect_file(root, config)? {
            out.push(desc);
        }
        return Ok(out);
    }

    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => continue,
        };

        let mut subdirs: BTreeSet<PathBuf> = BTreeSet::new();
        let mut files: BTreeSet<PathBuf> = BTreeSet::new();

        for entry_res in entries {
            let Ok(entry) = entry_res else {
                continue;
            };
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if !config.excluded_dirs.contains(name_str.as_ref()) {
                    subdirs.insert(path);
                }
            } else if ft.is_file() {
                files.insert(path);
            }
        }

        for fpath in files {
            if let Some(desc) = inspect_file(&fpath, config)? {
                out.push(desc);
            }
        }

        // Push subdirectories in reverse order so lexicographically smallest pops first.
        for sub in subdirs.into_iter().rev() {
            stack.push(sub);
        }
    }

    out.sort_by(|a, b| {
        b.priority_score
            .cmp(&a.priority_score)
            .then_with(|| a.path.cmp(&b.path))
    });

    Ok(out)
}

fn inspect_file(path: &Path, config: &DiscoverConfig) -> Result<Option<FileDescriptor>, ScanError> {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return Ok(None);
    };
    let Some(lang) = Lang::from_extension(ext) else {
        return Ok(None);
    };
    if lang == Lang::Header && !config.include_headers {
        return Ok(None);
    }
    let meta = fs::metadata(path)?;
    let size_bytes = meta.len();
    if size_bytes == 0 || size_bytes > config.max_file_bytes {
        return Ok(None);
    }
    let priority_score = compute_priority_score(path, lang, size_bytes);
    Ok(Some(FileDescriptor {
        path: path.to_path_buf(),
        size_bytes,
        lang,
        priority_score,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_descriptor_compact_size_and_iterative_discovery() {
        assert!(
            std::mem::size_of::<FileDescriptor>() <= 128,
            "FileDescriptor struct must remain compact (<= 128 bytes)"
        );

        let dir = std::env::temp_dir().join(format!("probare_scan_disc_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(dir.join("crypto"));
        let _ = fs::create_dir_all(dir.join("target"));
        let _ = fs::write(dir.join("crypto/aes.c"), "int aes(int x) { return x; }\n");
        let _ = fs::write(dir.join("libkern_obj.cpp"), "int obj_init(void) { return 1; }\n");
        let _ = fs::write(dir.join("util.rs"), "pub fn util() {}\n");
        let _ = fs::write(dir.join("mod.ll"), "define i32 @f() { ret i32 0 }\n");
        let _ = fs::write(dir.join("target/ignored.rs"), "fn ignored() {}\n");

        let cfg = DiscoverConfig::default();
        let found = match discover_files(&dir, &cfg) {
            Ok(v) => v,
            Err(e) => panic!("discover_files failed: {e}"),
        };

        assert_eq!(found.len(), 4);
        assert!(found.iter().any(|d| d.lang == Lang::Cpp));
        assert!(found
            .iter()
            .all(|d| !d.path.to_string_lossy().contains("/target/")));
        // crypto/aes.c has high priority bonus and must appear before util.rs.
        let pos_aes = found
            .iter()
            .position(|d| d.path.ends_with("crypto/aes.c"));
        let pos_util = found.iter().position(|d| d.path.ends_with("util.rs"));
        assert!(matches!((pos_aes, pos_util), (Some(a), Some(u)) if a < u));

        let _ = fs::remove_dir_all(&dir);
    }
}
