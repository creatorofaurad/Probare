//! Zero-dependency streaming `compile_commands.json` parser, configurable [`FlagProfile`]
//! normalizer (`Kbuild`, `GenericMake`, `DarwinClang`), direct `.ll` ingestion, and strict
//! `skipped(missing_headers)` classification.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::rss_guard::{run_guarded_command, GuardedTermination, RssLimits};
use crate::ScanError;

/// Compiler flag normalization profile for translating build commands to `clang -S -emit-llvm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FlagProfile {
    /// Linux kernel Kbuild flags (strips GCC-only kernel codegen/hardening flags).
    Kbuild,
    /// Standard GNU Make / CMake / Autotools C builds.
    GenericMake,
    /// macOS / Xcode / Apple Clang builds (strips `-arch`, framework, and Darwin version flags).
    DarwinClang,
}

impl FlagProfile {
    /// Parses a CLI `--profile` value (`kbuild`, `generic-make`, `darwin-clang`).
    pub fn from_cli_str(s: &str) -> Result<Self, ScanError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "kbuild" => Ok(Self::Kbuild),
            "generic-make" | "generic_make" | "make" => Ok(Self::GenericMake),
            "darwin-clang" | "darwin_clang" | "darwin" => Ok(Self::DarwinClang),
            other => Err(ScanError::InvalidConfig(format!(
                "unsupported flag profile '{other}'; expected kbuild, generic-make, or darwin-clang"
            ))),
        }
    }

    /// Canonical CLI name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Kbuild => "kbuild",
            Self::GenericMake => "generic-make",
            Self::DarwinClang => "darwin-clang",
        }
    }
}

/// Single entry parsed from a Clang compilation database (`compile_commands.json`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileCommand {
    /// Working directory of the compiler invocation.
    pub directory: PathBuf,
    /// Source file path referenced by the entry.
    pub file: PathBuf,
    /// Compiler argv tokens (normalized from either `"arguments"` or `"command"`).
    pub arguments: Vec<String>,
    /// Optional declared object output path.
    pub output: Option<PathBuf>,
}

impl CompileCommand {
    /// Resolves `self.file` relative to `self.directory` when `self.file` is relative.
    pub fn resolved_file(&self) -> PathBuf {
        if self.file.is_absolute() {
            self.file.clone()
        } else {
            self.directory.join(&self.file)
        }
    }
}

/// Splits a POSIX shell command string into argv tokens preserving single/double quotes and escapes.
pub fn split_shell_command(cmd: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut has_token = false;

    for ch in cmd.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            has_token = true;
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => escaped = true,
                _ => current.push(ch),
            }
            has_token = true;
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                has_token = true;
            }
            '\'' => {
                in_single = true;
                has_token = true;
            }
            '"' => {
                in_double = true;
                has_token = true;
            }
            c if c.is_whitespace() => {
                if has_token {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

/// Streaming zero-dependency parser for `compile_commands.json`.
///
/// Reads one JSON object at a time from a buffered file stream (never materializing the
/// entire compilation database DOM in RAM) and invokes `on_entry` for every entry.
pub fn stream_compile_commands<F>(path: &Path, mut on_entry: F) -> Result<usize, ScanError>
where
    F: FnMut(CompileCommand) -> Result<(), ScanError>,
{
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut buf = String::new();
    let mut in_obj = false;
    let mut depth: usize = 0;
    let mut in_str = false;
    let mut escaped = false;
    let mut obj_buf = String::new();
    let mut count = 0usize;

    loop {
        buf.clear();
        let n = reader.read_line(&mut buf)?;
        if n == 0 {
            break;
        }
        for ch in buf.chars() {
            if !in_obj {
                if ch == '{' {
                    in_obj = true;
                    depth = 1;
                    in_str = false;
                    escaped = false;
                    obj_buf.clear();
                    obj_buf.push('{');
                }
                continue;
            }

            obj_buf.push(ch);
            if in_str {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
            } else {
                match ch {
                    '"' => in_str = true,
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            let entry = parse_single_cdb_object(&obj_buf)?;
                            on_entry(entry)?;
                            count += 1;
                            in_obj = false;
                            obj_buf.clear();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if in_obj {
        return Err(ScanError::Parse(
            "unterminated JSON object in compile_commands.json".to_string(),
        ));
    }

    Ok(count)
}

/// Parses all entries of `compile_commands.json` using [`stream_compile_commands`].
pub fn parse_compile_commands(path: &Path) -> Result<Vec<CompileCommand>, ScanError> {
    let mut out = Vec::new();
    stream_compile_commands(path, |entry| {
        out.push(entry);
        Ok(())
    })?;
    Ok(out)
}

/// Builds a deterministic map from resolved file path to [`CompileCommand`].
pub fn index_compile_commands(path: &Path) -> Result<BTreeMap<PathBuf, CompileCommand>, ScanError> {
    let mut map = BTreeMap::new();
    stream_compile_commands(path, |entry| {
        let key = fs::canonicalize(entry.resolved_file()).unwrap_or_else(|_| entry.resolved_file());
        map.insert(key, entry);
        Ok(())
    })?;
    Ok(map)
}

/// Streams `compile_commands.json` in constant memory and retains ONLY entries matching `wanted`
/// (e.g. a recycled worker's 16-file batch), keeping memory `O(|wanted|)` even on 500 MB CDBs.
pub fn index_compile_commands_for_files(
    path: &Path,
    wanted: &std::collections::BTreeSet<PathBuf>,
) -> Result<BTreeMap<PathBuf, CompileCommand>, ScanError> {
    let mut map = BTreeMap::new();
    if wanted.is_empty() {
        return Ok(map);
    }
    stream_compile_commands(path, |entry| {
        let resolved = entry.resolved_file();
        if wanted.contains(&resolved) {
            map.insert(resolved, entry);
            return Ok(());
        }
        if let Ok(canon) = fs::canonicalize(&resolved) {
            if wanted.contains(&canon) {
                map.insert(canon, entry);
            }
        }
        Ok(())
    })?;
    Ok(map)
}

fn parse_single_cdb_object(obj: &str) -> Result<CompileCommand, ScanError> {
    let bytes = obj.as_bytes();
    let mut pos = 0usize;
    skip_ws(bytes, &mut pos);
    if pos >= bytes.len() || bytes[pos] != b'{' {
        return Err(ScanError::Parse("expected '{' for cdb entry".to_string()));
    }
    pos += 1;

    let mut directory = PathBuf::new();
    let mut file = PathBuf::new();
    let mut arguments: Option<Vec<String>> = None;
    let mut command_str: Option<String> = None;
    let mut output: Option<PathBuf> = None;

    loop {
        skip_ws(bytes, &mut pos);
        if pos >= bytes.len() {
            return Err(ScanError::Parse("unexpected EOF in cdb entry".to_string()));
        }
        if bytes[pos] == b'}' {
            break;
        }
        if bytes[pos] == b',' {
            pos += 1;
            continue;
        }
        let key = parse_json_string(bytes, &mut pos)?;
        skip_ws(bytes, &mut pos);
        if pos >= bytes.len() || bytes[pos] != b':' {
            return Err(ScanError::Parse(format!(
                "expected ':' after key '{key}' in cdb entry"
            )));
        }
        pos += 1;
        skip_ws(bytes, &mut pos);

        match key.as_str() {
            "directory" => directory = PathBuf::from(parse_json_string(bytes, &mut pos)?),
            "file" => file = PathBuf::from(parse_json_string(bytes, &mut pos)?),
            "output" => output = Some(PathBuf::from(parse_json_string(bytes, &mut pos)?)),
            "command" => command_str = Some(parse_json_string(bytes, &mut pos)?),
            "arguments" => arguments = Some(parse_json_string_array(bytes, &mut pos)?),
            _ => skip_json_value(bytes, &mut pos)?,
        }
    }

    let final_args = match (arguments, command_str) {
        (Some(a), _) => a,
        (None, Some(c)) => split_shell_command(&c),
        (None, None) => Vec::new(),
    };

    if file.as_os_str().is_empty() {
        return Err(ScanError::Parse(
            "compile_commands.json entry missing 'file' field".to_string(),
        ));
    }

    Ok(CompileCommand {
        directory,
        file,
        arguments: final_args,
        output,
    })
}

fn skip_ws(b: &[u8], pos: &mut usize) {
    while *pos < b.len() && b[*pos].is_ascii_whitespace() {
        *pos += 1;
    }
}

fn parse_json_string(b: &[u8], pos: &mut usize) -> Result<String, ScanError> {
    if *pos >= b.len() || b[*pos] != b'"' {
        return Err(ScanError::Parse("expected JSON string".to_string()));
    }
    *pos += 1;
    let mut out = String::new();
    while *pos < b.len() {
        let ch = b[*pos];
        *pos += 1;
        if ch == b'"' {
            return Ok(out);
        }
        if ch == b'\\' {
            if *pos >= b.len() {
                return Err(ScanError::Parse("unterminated string escape".to_string()));
            }
            let esc = b[*pos];
            *pos += 1;
            match esc {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'b' => out.push('\u{0008}'),
                b'f' => out.push('\u{000C}'),
                b'u' if *pos + 4 <= b.len() => {
                    let hex_str = std::str::from_utf8(&b[*pos..*pos + 4])
                        .map_err(|e| ScanError::Parse(e.to_string()))?;
                    let code = u32::from_str_radix(hex_str, 16)
                        .map_err(|e| ScanError::Parse(e.to_string()))?;
                    if let Some(c) = char::from_u32(code) {
                        out.push(c);
                    }
                    *pos += 4;
                }
                other => out.push(other as char),
            }
        } else {
            out.push(ch as char);
        }
    }
    Err(ScanError::Parse("unterminated JSON string".to_string()))
}

fn parse_json_string_array(b: &[u8], pos: &mut usize) -> Result<Vec<String>, ScanError> {
    if *pos >= b.len() || b[*pos] != b'[' {
        return Err(ScanError::Parse("expected JSON array".to_string()));
    }
    *pos += 1;
    let mut items = Vec::new();
    loop {
        skip_ws(b, pos);
        if *pos >= b.len() {
            return Err(ScanError::Parse("unterminated JSON array".to_string()));
        }
        if b[*pos] == b']' {
            *pos += 1;
            return Ok(items);
        }
        if b[*pos] == b',' {
            *pos += 1;
            continue;
        }
        items.push(parse_json_string(b, pos)?);
    }
}

fn skip_json_value(b: &[u8], pos: &mut usize) -> Result<(), ScanError> {
    skip_ws(b, pos);
    if *pos >= b.len() {
        return Err(ScanError::Parse("unexpected EOF skipping JSON value".to_string()));
    }
    match b[*pos] {
        b'"' => {
            let _ = parse_json_string(b, pos)?;
            Ok(())
        }
        b'[' | b'{' => {
            let mut depth = 0usize;
            let mut in_str = false;
            let mut esc = false;
            while *pos < b.len() {
                let c = b[*pos];
                *pos += 1;
                if in_str {
                    if esc {
                        esc = false;
                    } else if c == b'\\' {
                        esc = true;
                    } else if c == b'"' {
                        in_str = false;
                    }
                } else {
                    match c {
                        b'"' => in_str = true,
                        b'[' | b'{' => depth += 1,
                        b']' | b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                return Ok(());
                            }
                        }
                        _ => {}
                    }
                }
            }
            Err(ScanError::Parse("unterminated compound JSON value".to_string()))
        }
        _ => {
            while *pos < b.len() && !matches!(b[*pos], b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t')
            {
                *pos += 1;
            }
            Ok(())
        }
    }
}

/// Normalizes raw compiler argv from `compile_commands.json` into clean `clang -S -emit-llvm` flags
/// according to `profile`.
pub fn normalize_flags_for_llvm(args: &[String], profile: FlagProfile) -> Vec<String> {
    let mut out = vec![
        "-S".to_string(),
        "-emit-llvm".to_string(),
        "-O0".to_string(),
        "-gline-tables-only".to_string(),
        "-Xclang".to_string(),
        "-disable-O0-optnone".to_string(),
        "-Wno-everything".to_string(),
    ];

    // Skip argv[0] if it looks like a compiler binary name.
    let start_idx = args.first().map_or(0, |first| {
        if !first.starts_with('-')
            && (first.contains("gcc")
                || first.contains("clang")
                || first.ends_with("cc")
                || first.contains("c++"))
        {
            1
        } else {
            0
        }
    });

    let mut darwin_target_emitted = false;
    let mut i = start_idx;
    while i < args.len() {
        let arg = &args[i];

        // Two-token flags to drop completely.
        if matches!(
            arg.as_str(),
            "-o" | "-MF" | "-MT" | "-MQ" | "-x" | "-Xlinker" | "-mllvm"
        ) {
            i += 2;
            continue;
        }
        if profile == FlagProfile::DarwinClang && arg == "-arch" {
            if i + 1 < args.len() && !darwin_target_emitted {
                let target_triple = match args[i + 1].to_ascii_lowercase().as_str() {
                    "arm64e" | "arm64" | "arm64_32" | "aarch64" => {
                        Some("--target=aarch64-apple-darwin")
                    }
                    "x86_64" | "x86_64h" => Some("--target=x86_64-apple-darwin"),
                    "armv7" | "armv7s" | "armv7k" => Some("--target=armv7-apple-darwin"),
                    _ => None,
                };
                if let Some(triple) = target_triple {
                    out.push(triple.to_string());
                    darwin_target_emitted = true;
                }
            }
            i += 2;
            continue;
        }
        if profile == FlagProfile::DarwinClang
            && matches!(arg.as_str(), "-iframework" | "-F" | "-isysroot")
        {
            i += 2;
            continue;
        }

        // Two-token preprocessor flags to preserve verbatim.
        if matches!(
            arg.as_str(),
            "-I" | "-isystem" | "-iquote" | "-include" | "-D" | "-U"
        ) {
            if i + 1 < args.len() {
                out.push(arg.clone());
                out.push(args[i + 1].clone());
            }
            i += 2;
            continue;
        }

        // Preserve attached preprocessor and language standard flags.
        if arg.starts_with("-I")
            || arg.starts_with("-D")
            || arg.starts_with("-U")
            || arg.starts_with("-isystem")
            || arg.starts_with("-std=")
            || arg.starts_with("--target=")
        {
            if profile == FlagProfile::Kbuild && arg == "-DCC_HAVE_ASM_GOTO" {
                i += 1;
                continue;
            }
            out.push(arg.clone());
            i += 1;
            continue;
        }

        // Drop compilation mode, optimization, warning-as-error, depfile, sanitizer, and linker flags.
        if matches!(arg.as_str(), "-c" | "-S" | "-E" | "-MD" | "-MMD" | "-MP" | "-Werror")
            || arg.starts_with("-O")
            || arg.starts_with("-W")
            || arg.starts_with("-Wp,-MD")
            || arg.starts_with("-Wp,-MMD")
            || arg.starts_with("-Wa,")
            || arg.starts_with("-Wl,")
            || arg.starts_with("-fsanitize=")
            || arg.starts_with("-fprofile")
            || arg.starts_with("-fcoverage")
            || arg.starts_with("-flto")
        {
            i += 1;
            continue;
        }

        // Profile-specific stripping.
        let drop_for_profile = match profile {
            FlagProfile::Kbuild => {
                arg.starts_with("-mindirect-branch")
                    || arg.starts_with("-mfunction-return")
                    || arg.starts_with("-mharden-sls")
                    || arg.starts_with("-mpreferred-stack-boundary")
                    || arg.starts_with("-mrecord-mcount")
                    || arg.starts_with("-fconserve-stack")
                    || arg.starts_with("-fno-allow-store-data-races")
                    || arg.starts_with("-fzero-call-used-regs")
                    || arg.starts_with("-fpatchable-function-entry")
                    || arg.starts_with("-falign-jumps")
                    || arg.starts_with("-falign-loops")
                    || arg.starts_with("-fmin-function-alignment")
                    || arg.starts_with("-ftrivial-auto-var-init")
                    || arg.starts_with("-fno-delete-null-pointer-checks")
                    || arg == "-mno-fp-ret-in-387"
                    || arg == "-mskip-rax-setup"
                    || arg == "-maccumulate-outgoing-args"
            }
            FlagProfile::DarwinClang => {
                arg.starts_with("-mmacosx-version-min")
                    || arg.starts_with("-mios-version-min")
                    || arg.starts_with("-miphoneos-version-min")
                    || arg.starts_with("-fobjc-")
                    || arg.starts_with("-F")
            }
            FlagProfile::GenericMake => false,
        };
        if drop_for_profile {
            i += 1;
            continue;
        }

        // Drop positional source file arguments (caller supplies target source explicitly).
        if !arg.starts_with('-') {
            i += 1;
            continue;
        }

        // Preserve safe dialect flags like `-fno-strict-aliasing`, `-fwrapv`, `-funsigned-char`,
        // `-fms-extensions` (required by Linux 6.19+/ack-mainline Kbuild anonymous structs).
        if matches!(
            arg.as_str(),
            "-fno-strict-aliasing"
                | "-fwrapv"
                | "-funsigned-char"
                | "-fsigned-char"
                | "-nostdinc"
                | "-fms-extensions"
                | "-fshort-wchar"
                | "-mlittle-endian"
                | "-mbig-endian"
        ) {
            out.push(arg.clone());
        }

        i += 1;
    }

    out
}

/// Detects whether `clang` stderr failed due to an unresolvable `#include` header.
///
/// Returns `Some(Some(header_name))` when the missing header name is extracted,
/// `Some(None)` on generic missing-header error, or `None` for other diagnostics.
pub fn detect_missing_header(stderr: &str) -> Option<Option<String>> {
    for line in stderr.lines() {
        if let Some(pos) = line.find("fatal error:") {
            let tail = &line[pos + "fatal error:".len()..];
            if tail.contains("file not found") || tail.contains("No such file or directory") {
                if let Some(q1) = tail.find('\'') {
                    if let Some(q2) = tail[q1 + 1..].find('\'') {
                        return Some(Some(tail[q1 + 1..q1 + 1 + q2].to_string()));
                    }
                }
                if let Some(q1) = tail.find('"') {
                    if let Some(q2) = tail[q1 + 1..].find('"') {
                        return Some(Some(tail[q1 + 1..q1 + 1 + q2].to_string()));
                    }
                }
                return Some(None);
            }
        }
    }
    None
}

/// Outcome of ingesting a C translation unit or LLVM IR file for verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngestOutcome {
    /// Textual LLVM IR is ready at `ll_path` (`direct == true` when input was already `.ll`).
    LlvmIrReady {
        /// Path to the `.ll` module file.
        ll_path: PathBuf,
        /// Whether `.ll` was ingested directly without invoking `clang`.
        direct: bool,
    },
    /// Strictly logged `skipped(missing_headers)` when headers could not resolve.
    SkippedMissingHeaders {
        /// Extracted missing header name, if present in compiler diagnostics.
        header: Option<String>,
        /// Raw compiler `stderr` diagnostic.
        stderr: String,
    },
    /// Non-header compilation or guard failure.
    CompileError {
        /// Diagnostic message.
        stderr: String,
    },
}

/// Ingests either a `.ll` file directly or compiles a `.c` file via `clang -S -emit-llvm`
/// using normalized flags from `cdb_entry` under [`RssLimits`].
pub fn ingest_c_or_ll(
    source_path: &Path,
    cdb_entry: Option<&CompileCommand>,
    profile: FlagProfile,
    out_ll_path: &Path,
    limits: &RssLimits,
) -> Result<IngestOutcome, ScanError> {
    if source_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ll"))
    {
        return Ok(IngestOutcome::LlvmIrReady {
            ll_path: source_path.to_path_buf(),
            direct: true,
        });
    }

    if let Some(parent) = out_ll_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let raw_args = cdb_entry.map_or(&[][..], |e| e.arguments.as_slice());
    let mut norm_flags = normalize_flags_for_llvm(raw_args, profile);

    if let Some(parent) = source_path.parent() {
        if !parent.as_os_str().is_empty() {
            norm_flags.push(format!("-I{}", parent.display()));
        }
    }

    let is_cpp = source_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "cpp" | "cc" | "cxx"));
    let compiler_bin = if is_cpp { "clang++" } else { "clang" };

    let raw_ll_path = out_ll_path.with_extension("raw.ll");
    let mut cmd = Command::new(compiler_bin);
    if let Some(entry) = cdb_entry {
        if !entry.directory.as_os_str().is_empty() && entry.directory.is_dir() {
            cmd.current_dir(&entry.directory);
        }
    }
    cmd.args(&norm_flags);
    cmd.arg(source_path);
    cmd.arg("-o");
    cmd.arg(&raw_ll_path);

    let out = run_guarded_command(&mut cmd, limits)?;
    match out.termination {
        GuardedTermination::Completed(Some(0)) if raw_ll_path.is_file() => {
            // Promote stack locals to SSA via `opt -passes=mem2reg -S` and immediately delete raw IR.
            let mut opt_cmd = Command::new("opt");
            opt_cmd
                .args(["-passes=mem2reg", "-S"])
                .arg(&raw_ll_path)
                .arg("-o")
                .arg(out_ll_path);
            let opt_res = run_guarded_command(&mut opt_cmd, limits);
            match opt_res {
                Ok(opt_out)
                    if matches!(opt_out.termination, GuardedTermination::Completed(Some(0)))
                        && out_ll_path.is_file() =>
                {
                    let _ = fs::remove_file(&raw_ll_path);
                    Ok(IngestOutcome::LlvmIrReady {
                        ll_path: out_ll_path.to_path_buf(),
                        direct: false,
                    })
                }
                _ => {
                    // Fallback: move raw_ll to out_ll_path if `opt` is unavailable or fails,
                    // ensuring zero orphaned `.raw.ll` files remain on disk.
                    if fs::rename(&raw_ll_path, out_ll_path).is_err() {
                        let _ = fs::copy(&raw_ll_path, out_ll_path);
                        let _ = fs::remove_file(&raw_ll_path);
                    }
                    Ok(IngestOutcome::LlvmIrReady {
                        ll_path: out_ll_path.to_path_buf(),
                        direct: false,
                    })
                }
            }
        }
        GuardedTermination::Completed(_) => {
            let _ = fs::remove_file(&raw_ll_path);
            let _ = fs::remove_file(out_ll_path);
            if let Some(hdr) = detect_missing_header(&out.stderr) {
                Ok(IngestOutcome::SkippedMissingHeaders {
                    header: hdr,
                    stderr: out.stderr,
                })
            } else {
                Ok(IngestOutcome::CompileError { stderr: out.stderr })
            }
        }
        other => {
            let _ = fs::remove_file(&raw_ll_path);
            let _ = fs::remove_file(out_ll_path);
            Ok(IngestOutcome::CompileError {
                stderr: format!("{compiler_bin} aborted ({other:?}): {}", out.stderr),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_streaming_cdb_parser_flag_profiles_and_missing_header_detection() {
        let dir = std::env::temp_dir().join(format!("probare_scan_cdb_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);

        let cdb_path = dir.join("compile_commands.json");
        let cdb_json = r#"[
  {
    "directory": "/tmp/kbuild",
    "arguments": ["gcc", "-O2", "-c", "-Iinclude", "-DCONFIG_SMP=1", "-fconserve-stack", "-mindirect-branch=thunk-extern", "-DCC_HAVE_ASM_GOTO", "-Werror", "net/core.c", "-o", "net/core.o"],
    "file": "net/core.c"
  },
  {
    "directory": "/tmp/darwin",
    "command": "clang -arch arm64 -mmacosx-version-min=14.0 -I\"./inc dir\" -DFOO=1 -c main.c -o main.o",
    "file": "main.c"
  }
]"#;
        let _ = fs::write(&cdb_path, cdb_json);

        let entries = match parse_compile_commands(&cdb_path) {
            Ok(e) => e,
            Err(e) => panic!("parse_compile_commands failed: {e}"),
        };
        assert_eq!(entries.len(), 2);

        let kflags = normalize_flags_for_llvm(&entries[0].arguments, FlagProfile::Kbuild);
        assert!(kflags.contains(&"-emit-llvm".to_string()));
        assert!(kflags.contains(&"-Iinclude".to_string()));
        assert!(kflags.contains(&"-DCONFIG_SMP=1".to_string()));
        assert!(!kflags.iter().any(|f| f.contains("fconserve-stack")));
        assert!(!kflags.iter().any(|f| f.contains("mindirect-branch")));
        assert!(!kflags.iter().any(|f| f == "-Werror"));

        let kbuild_arm64: Vec<String> = [
            "clang",
            "--target=aarch64-linux-gnu",
            "-fms-extensions",
            "-fshort-wchar",
            "-mlittle-endian",
            "-O2",
            "-Werror",
            "-c",
            "hyp-main.c",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        let kbuild_arm64_norm = normalize_flags_for_llvm(&kbuild_arm64, FlagProfile::Kbuild);
        assert!(kbuild_arm64_norm.contains(&"--target=aarch64-linux-gnu".to_string()));
        assert!(kbuild_arm64_norm.contains(&"-fms-extensions".to_string()));
        assert!(kbuild_arm64_norm.contains(&"-fshort-wchar".to_string()));
        assert!(kbuild_arm64_norm.contains(&"-mlittle-endian".to_string()));
        assert!(!kbuild_arm64_norm.iter().any(|f| f == "-Werror"));

        let dflags = normalize_flags_for_llvm(&entries[1].arguments, FlagProfile::DarwinClang);
        assert!(dflags.contains(&"-I./inc dir".to_string()));
        assert!(dflags.contains(&"-DFOO=1".to_string()));
        assert!(dflags.contains(&"--target=aarch64-apple-darwin".to_string()));
        assert!(dflags.contains(&"-gline-tables-only".to_string()));
        assert!(!dflags.iter().any(|f| f == "-arch" || f == "arm64"));
        assert!(!dflags.iter().any(|f| f.contains("mmacosx-version-min")));

        let arm64e_args: Vec<String> = ["clang", "-arch", "arm64e", "-c", "ipc.c"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let arm64e_flags = normalize_flags_for_llvm(&arm64e_args, FlagProfile::DarwinClang);
        assert!(arm64e_flags.contains(&"--target=aarch64-apple-darwin".to_string()));
        assert!(arm64e_flags.contains(&"-gline-tables-only".to_string()));
        assert!(!arm64e_flags.iter().any(|f| f == "-arch" || f == "arm64e"));

        // Verify live missing-header classification.
        let missing_c = dir.join("missing.c");
        let _ = fs::write(&missing_c, "#include <nonexistent_probare_hdr_999.h>\nint f(void) { return 0; }\n");
        let res = match ingest_c_or_ll(
            &missing_c,
            None,
            FlagProfile::GenericMake,
            &dir.join("missing.ll"),
            &RssLimits::default(),
        ) {
            Ok(r) => r,
            Err(e) => panic!("ingest_c_or_ll failed: {e}"),
        };
        assert!(
            matches!(
                res,
                IngestOutcome::SkippedMissingHeaders {
                    header: Some(ref h),
                    ..
                } if h == "nonexistent_probare_hdr_999.h"
            ),
            "expected SkippedMissingHeaders, got {res:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
