//! Crash-safe append-only `ledger.jsonl` with 32-byte SHA-256 `--resume` caching,
//! streaming `findings.json` / `findings.sarif` emission, and recycled 16-file batch planning.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use probare_core::Sha256;

use crate::discover::FileDescriptor;
use crate::rss_guard::WORKER_RECYCLE_BATCH;
use crate::ScanError;

/// Verification status recorded per source unit in `ledger.jsonl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileStatus {
    /// All checked obligations were proved safe.
    Proved,
    /// At least one SMT obligation was refuted (pending or without sanitizer confirmation).
    Refuted,
    /// At least one defect was confirmed live by ASan/UBSan.
    ConfirmedDefect,
    /// Skipped strictly because required C headers could not be resolved.
    SkippedMissingHeaders,
    /// Frontend encountered an unsupported construct (logged cleanly, 0 panics).
    Unsupported,
    /// Verification or compilation timed out under the RSS/time guard.
    Timeout,
    /// Worker hit RSS cap and recycled cleanly.
    RssRecycled,
    /// Unrecoverable parse/IO error logged without panicking.
    Error,
}

impl FileStatus {
    /// Canonical lowercase status string for `ledger.jsonl`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Proved => "proved",
            Self::Refuted => "refuted",
            Self::ConfirmedDefect => "confirmed_defect",
            Self::SkippedMissingHeaders => "skipped(missing_headers)",
            Self::Unsupported => "unsupported",
            Self::Timeout => "timeout",
            Self::RssRecycled => "rss_recycled",
            Self::Error => "error",
        }
    }

    /// Parses a status token from `ledger.jsonl`.
    pub fn from_str_token(s: &str) -> Option<Self> {
        match s {
            "proved" => Some(Self::Proved),
            "refuted" => Some(Self::Refuted),
            "confirmed_defect" => Some(Self::ConfirmedDefect),
            "skipped(missing_headers)" => Some(Self::SkippedMissingHeaders),
            "unsupported" => Some(Self::Unsupported),
            "timeout" => Some(Self::Timeout),
            "rss_recycled" => Some(Self::RssRecycled),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// Single append-only record stored in `ledger.jsonl`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerEntry {
    /// Normalized file path.
    pub file_path: String,
    /// 64-char lowercase hex encoding of the 32-byte SHA-256 content + profile digest.
    pub sha256: String,
    /// Language string (`"c"`, `"rust"`, `"llvm-ir"`).
    pub lang: String,
    /// Verification outcome status.
    pub status: FileStatus,
    /// Number of obligations or checks executed.
    pub obligations_checked: usize,
    /// Number of findings emitted for this file.
    pub findings_count: usize,
    /// Short deterministic diagnostic note.
    pub detail: String,
}

impl LedgerEntry {
    /// Serializes this entry as a single canonical JSONL line (no trailing newline).
    pub fn to_json_line(&self) -> String {
        format!(
            "{{\"detail\":\"{}\",\"file_path\":\"{}\",\"findings_count\":{},\"lang\":\"{}\",\"obligations_checked\":{},\"sha256\":\"{}\",\"status\":\"{}\"}}",
            escape_json_str(&self.detail),
            escape_json_str(&self.file_path),
            self.findings_count,
            escape_json_str(&self.lang),
            self.obligations_checked,
            escape_json_str(&self.sha256),
            self.status.as_str(),
        )
    }

    /// Parses a single canonical JSONL line back into a [`LedgerEntry`].
    pub fn from_json_line(line: &str) -> Option<Self> {
        let trimmed = line.trim();
        if !(trimmed.starts_with('{') && trimmed.ends_with('}')) {
            return None;
        }
        let file_path = extract_json_str_field(trimmed, "file_path")?;
        let sha256 = extract_json_str_field(trimmed, "sha256")?;
        let lang = extract_json_str_field(trimmed, "lang")?;
        let status_s = extract_json_str_field(trimmed, "status")?;
        let status = FileStatus::from_str_token(&status_s)?;
        let detail = extract_json_str_field(trimmed, "detail").unwrap_or_default();
        let obligations_checked =
            extract_json_usize_field(trimmed, "obligations_checked").unwrap_or(0);
        let findings_count = extract_json_usize_field(trimmed, "findings_count").unwrap_or(0);
        Some(Self {
            file_path,
            sha256,
            lang,
            status,
            obligations_checked,
            findings_count,
            detail,
        })
    }
}

/// Escapes a string for JSON literal emission.
pub fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn extract_json_str_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let pos = json.find(&needle)?;
    let rest = &json[pos + needle.len()..];
    let mut out = String::new();
    let mut esc = false;
    for ch in rest.chars() {
        if esc {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_json_usize_field(json: &str, key: &str) -> Option<usize> {
    let needle = format!("\"{key}\":");
    let pos = json.find(&needle)?;
    let rest = json[pos + needle.len()..].trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().ok()
}

/// Streams a file in 64 KiB chunks to compute its 32-byte SHA-256 hex digest salted by `profile_salt`.
pub fn hash_file_sha256(path: &Path, profile_salt: &str) -> Result<String, ScanError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    hasher.update(profile_salt.as_bytes());
    hasher.update(b"\0");
    let mut buf = [0u8; 65_536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(probare_core::encode_hex_32(&digest))
}

/// Crash-safe append-only `ledger.jsonl` supporting deterministic SHA-256 `--resume`.
#[derive(Debug)]
pub struct Ledger {
    path: PathBuf,
    completed: BTreeMap<String, LedgerEntry>,
}

impl Ledger {
    /// Opens or creates a crash-safe `ledger.jsonl` at `path`, replaying all valid lines
    /// and tolerating any truncated trailing line left by an abrupt `SIGKILL` or power loss.
    pub fn open(path: &Path) -> Result<Self, ScanError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut completed = BTreeMap::new();
        let mut needs_repair = false;
        if path.is_file() {
            let file = File::open(path)?;
            let mut reader = BufReader::new(file);
            let mut raw_line = String::new();
            loop {
                raw_line.clear();
                let n = reader.read_line(&mut raw_line)?;
                if n == 0 {
                    break;
                }
                let ends_with_nl = raw_line.ends_with('\n');
                let trimmed = raw_line.trim();
                if trimmed.is_empty() {
                    if !ends_with_nl {
                        needs_repair = true;
                    }
                    continue;
                }
                if let Some(entry) = LedgerEntry::from_json_line(trimmed) {
                    completed.insert(entry.file_path.clone(), entry);
                    if !ends_with_nl {
                        needs_repair = true;
                    }
                } else {
                    needs_repair = true;
                }
            }
        }
        // Crash-recovery compaction: if a torn trailing write (SIGKILL / power loss) left an
        // unterminated or corrupt line, atomically rewrite the valid ledger entries so subsequent
        // `append()` calls never concatenate onto a corrupt tail line.
        if needs_repair {
            let tmp_path = path.with_extension("jsonl.repair");
            {
                let mut w = BufWriter::new(File::create(&tmp_path)?);
                for entry in completed.values() {
                    writeln!(w, "{}", entry.to_json_line())?;
                }
                w.flush()?;
                w.get_ref().sync_data()?;
            }
            fs::rename(&tmp_path, path)?;
        }
        Ok(Self {
            path: path.to_path_buf(),
            completed,
        })
    }

    /// Returns `true` iff `file_path` already has a completed ledger entry matching `sha256`.
    pub fn is_cached(&self, file_path: &str, sha256: &str) -> bool {
        self.completed
            .get(file_path)
            .is_some_and(|e| e.sha256 == sha256)
    }

    /// Returns a previously recorded [`LedgerEntry`] for `file_path`, if any.
    pub fn get(&self, file_path: &str) -> Option<&LedgerEntry> {
        self.completed.get(file_path)
    }

    /// All recorded entries in deterministic `BTreeMap` path order.
    pub fn entries(&self) -> &BTreeMap<String, LedgerEntry> {
        &self.completed
    }

    /// Appends `entry` to `ledger.jsonl`, flushes, and calls `sync_data()` for crash safety.
    pub fn append(&mut self, entry: LedgerEntry) -> Result<(), ScanError> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        let line = entry.to_json_line();
        writeln!(file, "{line}")?;
        file.flush()?;
        file.sync_data()?;
        self.completed.insert(entry.file_path.clone(), entry);
        Ok(())
    }
}

/// Compact finding streamed incrementally to `findings.json` and `findings.sarif`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamFinding {
    /// Relative or canonical source path.
    pub file_path: String,
    /// 1-based line number (`1` when unknown).
    pub line: u32,
    /// Enclosing function name.
    pub function_name: String,
    /// Canonical rule / obligation identifier.
    pub rule_id: String,
    /// SARIF severity level (`"error"`, `"warning"`, `"note"`).
    pub level: String,
    /// Human-readable deterministic explanation.
    pub message: String,
    /// Canonical violated obligation kind.
    pub obligation_kind: String,
    /// Whether live ASan/UBSan confirmed this defect.
    pub confirmed: bool,
}

impl StreamFinding {
    /// Parses a canonical JSONL line emitted by [`StreamingFindingsWriter::push`].
    pub fn from_json_line(line: &str) -> Option<Self> {
        let trimmed = line.trim();
        if !(trimmed.starts_with('{') && trimmed.ends_with('}')) {
            return None;
        }
        let file_path = extract_json_str_field(trimmed, "file_path")?;
        let function_name = extract_json_str_field(trimmed, "function_name")?;
        let rule_id = extract_json_str_field(trimmed, "rule_id")?;
        let level = extract_json_str_field(trimmed, "level")?;
        let obligation_kind = extract_json_str_field(trimmed, "obligation_kind")?;
        let message = extract_json_str_field(trimmed, "message").unwrap_or_default();
        let line = extract_json_usize_field(trimmed, "line").unwrap_or(1) as u32;
        let confirmed = trimmed.contains("\"confirmed\":true");
        Some(Self {
            file_path,
            line,
            function_name,
            rule_id,
            level,
            message,
            obligation_kind,
            confirmed,
        })
    }
}

/// Incremental streaming writer for `findings.jsonl`, `findings.json`, and `findings.sarif`.
#[derive(Debug)]
pub struct StreamingFindingsWriter {
    out_dir: PathBuf,
    jsonl_path: PathBuf,
    findings: Vec<StreamFinding>,
}

impl StreamingFindingsWriter {
    /// Initializes a streaming findings writer in `out_dir` (fresh run).
    pub fn new(out_dir: &Path) -> Result<Self, ScanError> {
        Self::open_with_resume(out_dir, false)
    }

    /// Initializes a streaming findings writer in `out_dir`.
    ///
    /// When `resume == true`, replays previously persisted findings from `findings.jsonl`
    /// so deterministic `--resume` runs emit identical reports and `.pch` v3 certificates.
    /// When `resume == false`, truncates any stale `findings.jsonl`.
    pub fn open_with_resume(out_dir: &Path, resume: bool) -> Result<Self, ScanError> {
        fs::create_dir_all(out_dir)?;
        let jsonl_path = out_dir.join("findings.jsonl");
        let mut findings = Vec::new();
        if resume && jsonl_path.is_file() {
            let file = File::open(&jsonl_path)?;
            let reader = BufReader::new(file);
            for line_res in reader.lines() {
                let Ok(line) = line_res else {
                    break;
                };
                if let Some(sf) = StreamFinding::from_json_line(&line) {
                    findings.push(sf);
                }
            }
        } else if !resume && jsonl_path.is_file() {
            let _ = fs::remove_file(&jsonl_path);
        }
        Ok(Self {
            out_dir: out_dir.to_path_buf(),
            jsonl_path,
            findings,
        })
    }

    /// Appends one finding immediately to `findings.jsonl` and records it for SARIF/JSON finalization.
    pub fn push(&mut self, finding: StreamFinding) -> Result<(), ScanError> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.jsonl_path)?;
        writeln!(
            file,
            "{{\"confirmed\":{},\"file_path\":\"{}\",\"function_name\":\"{}\",\"level\":\"{}\",\"line\":{},\"message\":\"{}\",\"obligation_kind\":\"{}\",\"rule_id\":\"{}\"}}",
            finding.confirmed,
            escape_json_str(&finding.file_path),
            escape_json_str(&finding.function_name),
            escape_json_str(&finding.level),
            finding.line,
            escape_json_str(&finding.message),
            escape_json_str(&finding.obligation_kind),
            escape_json_str(&finding.rule_id),
        )?;
        file.flush()?;
        self.findings.push(finding);
        Ok(())
    }

    /// Returns all streamed findings collected so far.
    pub fn findings(&self) -> &[StreamFinding] {
        &self.findings
    }

    /// Finalizes deterministic `findings.json` and valid SARIF 2.1.0 `findings.sarif` on disk.
    pub fn finalize(&self) -> Result<(PathBuf, PathBuf), ScanError> {
        let json_path = self.out_dir.join("findings.json");
        let sarif_path = self.out_dir.join("findings.sarif");

        // Write findings.json via buffered streaming writer.
        {
            let mut w = BufWriter::new(File::create(&json_path)?);
            writeln!(w, "{{")?;
            writeln!(
                w,
                "  \"spec_version\": \"{}\",",
                escape_json_str(probare_core::VECTOR_B_SPEC_VERSION)
            )?;
            writeln!(w, "  \"total_findings\": {},", self.findings.len())?;
            writeln!(w, "  \"findings\": [")?;
            for (idx, f) in self.findings.iter().enumerate() {
                let comma = if idx + 1 < self.findings.len() { "," } else { "" };
                writeln!(
                    w,
                    "    {{\"file_path\":\"{}\",\"line\":{},\"function_name\":\"{}\",\"rule_id\":\"{}\",\"level\":\"{}\",\"obligation_kind\":\"{}\",\"confirmed\":{},\"message\":\"{}\"}}{comma}",
                    escape_json_str(&f.file_path),
                    f.line,
                    escape_json_str(&f.function_name),
                    escape_json_str(&f.rule_id),
                    escape_json_str(&f.level),
                    escape_json_str(&f.obligation_kind),
                    f.confirmed,
                    escape_json_str(&f.message),
                )?;
            }
            writeln!(w, "  ]")?;
            writeln!(w, "}}")?;
            w.flush()?;
        }

        // Write valid SARIF 2.1.0 findings.sarif via buffered streaming writer.
        {
            let mut w = BufWriter::new(File::create(&sarif_path)?);
            writeln!(w, "{{")?;
            writeln!(
                w,
                "  \"$schema\": \"https://json.schemastore.org/sarif-2.1.0.json\","
            )?;
            writeln!(w, "  \"version\": \"2.1.0\",")?;
            writeln!(w, "  \"runs\": [")?;
            writeln!(w, "    {{")?;
            writeln!(w, "      \"tool\": {{")?;
            writeln!(w, "        \"driver\": {{")?;
            writeln!(w, "          \"name\": \"probare\",")?;
            writeln!(
                w,
                "          \"version\": \"{}\",",
                escape_json_str(probare_core::VECTOR_B_SPEC_VERSION)
            )?;
            writeln!(
                w,
                "          \"informationUri\": \"https://github.com/creatorofaurad/Probare\""
            )?;
            writeln!(w, "        }}")?;
            writeln!(w, "      }},")?;
            writeln!(w, "      \"results\": [")?;
            for (idx, f) in self.findings.iter().enumerate() {
                let comma = if idx + 1 < self.findings.len() { "," } else { "" };
                let start_line = f.line.max(1);
                writeln!(
                    w,
                    "        {{\"ruleId\":\"{}\",\"level\":\"{}\",\"message\":{{\"text\":\"{}\"}},\"locations\":[{{\"physicalLocation\":{{\"artifactLocation\":{{\"uri\":\"{}\"}},\"region\":{{\"startLine\":{start_line}}}}}}}],\"properties\":{{\"function\":\"{}\",\"obligationKind\":\"{}\",\"confirmedDefect\":{}}}}}{comma}",
                    escape_json_str(&f.rule_id),
                    escape_json_str(&f.level),
                    escape_json_str(&f.message),
                    escape_json_str(&f.file_path),
                    escape_json_str(&f.function_name),
                    escape_json_str(&f.obligation_kind),
                    f.confirmed,
                )?;
            }
            writeln!(w, "      ]")?;
            writeln!(w, "    }}")?;
            writeln!(w, "  ]")?;
            writeln!(w, "}}")?;
            w.flush()?;
        }

        Ok((json_path, sarif_path))
    }
}

/// Filters `descriptors` against `ledger` when `resume == true` and partitions remaining files
/// into recycled worker batches of at most [`WORKER_RECYCLE_BATCH`] (16) files each.
///
/// Returns `(batches, cached_skipped_count)`.
pub fn plan_worker_batches(
    descriptors: &[FileDescriptor],
    ledger: &Ledger,
    resume: bool,
    profile_salt: &str,
) -> Result<(Vec<Vec<FileDescriptor>>, usize), ScanError> {
    let mut pending = Vec::new();
    let mut cached_skipped = 0usize;

    for desc in descriptors {
        let key = desc.path.to_string_lossy();
        if resume {
            let digest = hash_file_sha256(&desc.path, profile_salt)?;
            if ledger.is_cached(&key, &digest) {
                cached_skipped += 1;
                continue;
            }
        }
        pending.push(desc.clone());
    }

    let mut batches = Vec::new();
    for chunk in pending.chunks(WORKER_RECYCLE_BATCH) {
        batches.push(chunk.to_vec());
    }

    Ok((batches, cached_skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discover::Lang;

    #[test]
    fn test_crash_safe_ledger_resume_and_batch_recycling() {
        let dir = std::env::temp_dir().join(format!("probare_scan_ledger_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);

        let src_a = dir.join("a.c");
        let _ = fs::write(&src_a, "int a(void) { return 1; }\n");
        let sha_a = match hash_file_sha256(&src_a, "generic-make") {
            Ok(h) => h,
            Err(e) => panic!("hash failed: {e}"),
        };
        assert_eq!(sha_a.len(), 64);

        let ledger_path = dir.join("ledger.jsonl");
        {
            let mut ledger = match Ledger::open(&ledger_path) {
                Ok(l) => l,
                Err(e) => panic!("ledger open failed: {e}"),
            };
            let res = ledger.append(LedgerEntry {
                file_path: src_a.to_string_lossy().into_owned(),
                sha256: sha_a.clone(),
                lang: "c".to_string(),
                status: FileStatus::Proved,
                obligations_checked: 4,
                findings_count: 0,
                detail: "ok".to_string(),
            });
            assert!(res.is_ok());
        }

        // Simulate crash leaving a truncated trailing line in ledger.jsonl.
        let mut raw = fs::read_to_string(&ledger_path).unwrap_or_default();
        raw.push_str("{\"file_path\":\"broken_truncated");
        let _ = fs::write(&ledger_path, raw);

        // Re-opening recovers cleanly, compacts away the torn tail, caches unchanged file a.c,
        // and allows subsequent appends without corrupting the next JSONL record!
        let mut reopened = match Ledger::open(&ledger_path) {
            Ok(l) => l,
            Err(e) => panic!("reopen failed: {e}"),
        };
        assert!(reopened.is_cached(&src_a.to_string_lossy(), &sha_a));
        assert!(reopened.get("broken_truncated").is_none());

        let src_b = dir.join("b.c");
        let _ = fs::write(&src_b, "int b(void) { return 2; }\n");
        let sha_b = hash_file_sha256(&src_b, "generic-make").unwrap_or_default();
        assert!(reopened
            .append(LedgerEntry {
                file_path: src_b.to_string_lossy().into_owned(),
                sha256: sha_b.clone(),
                lang: "c".to_string(),
                status: FileStatus::Proved,
                obligations_checked: 2,
                findings_count: 0,
                detail: "ok".to_string(),
            })
            .is_ok());
        let reopened_after_append = match Ledger::open(&ledger_path) {
            Ok(l) => l,
            Err(e) => panic!("reopen after append failed: {e}"),
        };
        assert_eq!(reopened_after_append.entries().len(), 2);
        assert!(reopened_after_append.is_cached(&src_a.to_string_lossy(), &sha_a));
        assert!(reopened_after_append.is_cached(&src_b.to_string_lossy(), &sha_b));
        assert!(reopened_after_append.get("broken_truncated").is_none());

        let descs: Vec<FileDescriptor> = (0..20)
            .map(|i| {
                let p = if i == 0 {
                    src_a.clone()
                } else {
                    let f = dir.join(format!("f_{i}.c"));
                    let _ = fs::write(&f, format!("int f_{i}(void) {{ return {i}; }}\n"));
                    f
                };
                FileDescriptor {
                    path: p,
                    size_bytes: 32,
                    lang: Lang::C,
                    priority_score: 100,
                }
            })
            .collect();

        let (batches, skipped) =
            match plan_worker_batches(&descs, &reopened, true, "generic-make") {
                Ok(v) => v,
                Err(e) => panic!("plan_worker_batches failed: {e}"),
            };
        assert_eq!(skipped, 1);
        // 19 remaining files split into 16 + 3 recycled worker batches.
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].len(), 16);
        assert_eq!(batches[1].len(), 3);

        // Verify streaming findings writer emits JSON and SARIF 2.1.0.
        let mut fw = match StreamingFindingsWriter::new(&dir) {
            Ok(w) => w,
            Err(e) => panic!("findings writer failed: {e}"),
        };
        assert!(fw
            .push(StreamFinding {
                file_path: "a.c".to_string(),
                line: 1,
                function_name: "a".to_string(),
                rule_id: "probare.oob".to_string(),
                level: "error".to_string(),
                message: "bounds check violated".to_string(),
                obligation_kind: "Oob".to_string(),
                confirmed: true,
            })
            .is_ok());
        let (json_p, sarif_p) = match fw.finalize() {
            Ok(p) => p,
            Err(e) => panic!("finalize failed: {e}"),
        };
        assert!(json_p.is_file());
        let sarif_txt = fs::read_to_string(&sarif_p).unwrap_or_default();
        assert!(sarif_txt.contains("\"version\": \"2.1.0\""));
        assert!(sarif_txt.contains("probare.oob"));

        let _ = fs::remove_dir_all(&dir);
    }
}
