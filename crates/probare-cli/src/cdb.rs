//! Self-contained `compile_commands.json` (`--cdb`) reader and Kbuild C flag normalizer.

use std::fs;
use std::path::{Path, PathBuf};

/// Parsed C compilation flags extracted from CLI arguments and/or `compile_commands.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompileFlags {
    /// `-I <dir>` include search paths.
    pub include_dirs: Vec<PathBuf>,
    /// `-isystem <dir>` system include search paths.
    pub system_include_dirs: Vec<PathBuf>,
    /// `-include <file>` forced header includes.
    pub forced_includes: Vec<PathBuf>,
    /// `-imacros <file>` macro-only header includes.
    pub imacros: Vec<PathBuf>,
    /// `-D <NAME[=VAL]>` macro definitions.
    pub defines: Vec<String>,
    /// `-U <NAME>` macro undefines.
    pub undefines: Vec<String>,
    /// `-nostdinc` suppress built-in/standard header fallback.
    pub nostdinc: bool,
    /// Optional `-O*` optimization flag from Kbuild/CDB (otherwise Probare defaults to `-O0`).
    pub opt_level: Option<String>,
    /// Compiler flags forwarded to `clang` (`-std=...`, `-f*`, `-m*`, `-W*`, `--sysroot`, `--target`, `-Wp,*`).
    pub passthrough: Vec<String>,
    /// Working directory (`directory` from CDB entry, if any) so relative `-I` / `-include` resolve identically.
    pub work_dir: Option<PathBuf>,
}

impl CompileFlags {
    /// Parses a single compiler argument slice (shared by CLI parser and `--cdb` entry extractor).
    /// Returns the number of elements consumed (`1` or `2`), or `None` if unrecognized as a compiler flag.
    pub fn consume_compiler_arg(
        &mut self,
        args: &[String],
        idx: usize,
        base_dir: Option<&Path>,
    ) -> Option<usize> {
        let arg = args.get(idx)?.as_str();
        let resolve = |raw: &str| -> PathBuf {
            let p = PathBuf::from(raw);
            if p.is_relative() {
                if let Some(base) = base_dir {
                    return base.join(p);
                }
            }
            p
        };

        if arg == "-nostdinc" {
            self.nostdinc = true;
            return Some(1);
        }
        if arg == "-I" {
            let val = args.get(idx + 1)?;
            self.include_dirs.push(resolve(val));
            return Some(2);
        }
        if let Some(inc) = arg.strip_prefix("-I") {
            if !inc.is_empty() {
                self.include_dirs.push(resolve(inc));
                return Some(1);
            }
        }
        if arg == "-isystem" {
            let val = args.get(idx + 1)?;
            self.system_include_dirs.push(resolve(val));
            return Some(2);
        }
        if let Some(inc) = arg.strip_prefix("-isystem") {
            if !inc.is_empty() {
                self.system_include_dirs.push(resolve(inc));
                return Some(1);
            }
        }
        if arg == "-include" {
            let val = args.get(idx + 1)?;
            self.forced_includes.push(resolve(val));
            return Some(2);
        }
        if let Some(inc) = arg.strip_prefix("-include=") {
            self.forced_includes.push(resolve(inc));
            return Some(1);
        }
        if arg == "-imacros" {
            let val = args.get(idx + 1)?;
            self.imacros.push(resolve(val));
            return Some(2);
        }
        if let Some(inc) = arg.strip_prefix("-imacros=") {
            self.imacros.push(resolve(inc));
            return Some(1);
        }
        if arg == "-D" {
            let val = args.get(idx + 1)?;
            self.defines.push(val.clone());
            return Some(2);
        }
        if let Some(def) = arg.strip_prefix("-D") {
            if !def.is_empty() {
                self.defines.push(def.to_string());
                return Some(1);
            }
        }
        if arg == "-U" {
            let val = args.get(idx + 1)?;
            self.undefines.push(val.clone());
            return Some(2);
        }
        if let Some(u) = arg.strip_prefix("-U") {
            if !u.is_empty() {
                self.undefines.push(u.to_string());
                return Some(1);
            }
        }
        if arg == "--sysroot" || arg == "-isysroot" {
            let val = args.get(idx + 1)?;
            self.passthrough.push(arg.to_string());
            self.passthrough
                .push(resolve(val).to_string_lossy().into_owned());
            return Some(2);
        }
        if let Some(sr) = arg.strip_prefix("--sysroot=") {
            self.passthrough
                .push(format!("--sysroot={}", resolve(sr).display()));
            return Some(1);
        }
        if arg == "--target" || arg == "-target" {
            let val = args.get(idx + 1)?;
            self.passthrough.push(arg.to_string());
            self.passthrough.push(val.clone());
            return Some(2);
        }
        if arg.starts_with("--target=") {
            self.passthrough.push(arg.to_string());
            return Some(1);
        }
        if let Some(wp) = arg.strip_prefix("-Wp,") {
            // Forward preprocessor passthrough excluding depfile emission (-MD/-MMD/-MF).
            let items: Vec<&str> = wp
                .split(',')
                .filter(|p| {
                    !p.starts_with("-MD")
                        && !p.starts_with("-MMD")
                        && !p.starts_with("-MF")
                        && !p.starts_with("-MT")
                        && !p.starts_with("-MQ")
                })
                .collect();
            for item in items {
                if !item.is_empty() {
                    self.passthrough.push("-Xpreprocessor".to_string());
                    self.passthrough.push(item.to_string());
                }
            }
            return Some(1);
        }
        if matches!(arg, "-O0" | "-O1" | "-O2" | "-O3" | "-Os" | "-Oz") {
            self.opt_level = Some(arg.to_string());
            return Some(1);
        }
        if arg.starts_with("-std=")
            || arg.starts_with("-f")
            || arg.starts_with("-m")
            || arg.starts_with("-W")
            || arg == "-no-integrated-as"
            || arg == "--param"
            || arg.starts_with("--param=")
        {
            if arg == "--param" {
                if let Some(v) = args.get(idx + 1) {
                    self.passthrough.push(arg.to_string());
                    self.passthrough.push(v.clone());
                    return Some(2);
                }
            }
            // Strip sanitizers/LTO/profile flags injected by build systems that conflict with clean IR extraction.
            if !arg.starts_with("-fsanitize") && !arg.starts_with("-flto") {
                self.passthrough.push(arg.to_string());
            }
            return Some(1);
        }
        None
    }

    /// Merges flags from `other` (with CLI overrides appended after CDB flags).
    pub fn extend_from(&mut self, other: &CompileFlags) {
        self.include_dirs.extend(other.include_dirs.iter().cloned());
        self.system_include_dirs
            .extend(other.system_include_dirs.iter().cloned());
        self.forced_includes
            .extend(other.forced_includes.iter().cloned());
        self.imacros.extend(other.imacros.iter().cloned());
        self.defines.extend(other.defines.iter().cloned());
        self.undefines.extend(other.undefines.iter().cloned());
        self.nostdinc |= other.nostdinc;
        if other.opt_level.is_some() {
            self.opt_level = other.opt_level.clone();
        }
        self.passthrough.extend(other.passthrough.iter().cloned());
        if self.work_dir.is_none() {
            self.work_dir = other.work_dir.clone();
        }
    }
}

#[derive(Clone, Debug)]
struct CdbEntry {
    directory: PathBuf,
    file: String,
    args: Vec<String>,
}

/// Loads compiler flags for `source_file` from a JSON compilation database (`compile_commands.json`).
pub fn load_flags_from_cdb(cdb_path: &Path, source_file: &Path) -> Result<CompileFlags, String> {
    let raw = fs::read_to_string(cdb_path)
        .map_err(|e| format!("failed reading --cdb '{}': {e}", cdb_path.display()))?;
    let entries = parse_cdb_entries(&raw)?;
    let target_canon = fs::canonicalize(source_file).ok();
    let target_name = source_file.file_name().and_then(|s| s.to_str());

    let mut matched: Option<&CdbEntry> = None;
    for entry in &entries {
        let ep = Path::new(&entry.file);
        let full = if ep.is_relative() {
            entry.directory.join(ep)
        } else {
            ep.to_path_buf()
        };
        if full == source_file || ep == source_file {
            matched = Some(entry);
            break;
        }
        if let (Some(tc), Ok(fc)) = (&target_canon, fs::canonicalize(&full)) {
            if &fc == tc {
                matched = Some(entry);
                break;
            }
        }
    }
    if matched.is_none() {
        if let Some(tname) = target_name {
            matched = entries
                .iter()
                .find(|e| Path::new(&e.file).file_name().and_then(|s| s.to_str()) == Some(tname));
        }
    }

    let entry = matched.ok_or_else(|| {
        format!(
            "no entry matching '{}' found in '{}'",
            source_file.display(),
            cdb_path.display()
        )
    })?;

    let mut flags = CompileFlags {
        work_dir: Some(entry.directory.clone()),
        ..Default::default()
    };
    let mut i = usize::from(!entry.args.is_empty()); // skip argv[0] compiler binary
    while i < entry.args.len() {
        let cur = entry.args[i].as_str();
        if matches!(cur, "-o" | "-MF" | "-MT" | "-MQ" | "-MQ=") {
            i += 2;
            continue;
        }
        if matches!(cur, "-c" | "-S" | "-E" | "-MD" | "-MMD" | "-MP") {
            i += 1;
            continue;
        }
        if let Some(step) = flags.consume_compiler_arg(&entry.args, i, Some(&entry.directory)) {
            i += step;
        } else {
            i += 1;
        }
    }
    Ok(flags)
}

fn split_shell_command(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            if in_token {
                out.push(std::mem::take(&mut cur));
                in_token = false;
            }
        } else if c == '\'' {
            in_token = true;
            for ch in chars.by_ref() {
                if ch == '\'' {
                    break;
                }
                cur.push(ch);
            }
        } else if c == '"' {
            in_token = true;
            while let Some(ch) = chars.next() {
                if ch == '"' {
                    break;
                }
                if ch == '\\' {
                    if let Some(esc) = chars.next() {
                        cur.push(esc);
                        continue;
                    }
                }
                cur.push(ch);
            }
        } else if c == '\\' {
            in_token = true;
            if let Some(esc) = chars.next() {
                cur.push(esc);
            }
        } else {
            in_token = true;
            cur.push(c);
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

fn parse_cdb_entries(raw: &str) -> Result<Vec<CdbEntry>, String> {
    let b = raw.as_bytes();
    let mut pos = 0usize;
    skip_ws(b, &mut pos);
    expect_byte(b, &mut pos, b'[')?;
    let mut out = Vec::new();
    loop {
        skip_ws(b, &mut pos);
        if b.get(pos) == Some(&b']') {
            break;
        }
        let mut dir: Option<String> = None;
        let mut file: Option<String> = None;
        let mut cmd: Option<String> = None;
        let mut arguments: Option<Vec<String>> = None;

        expect_byte(b, &mut pos, b'{')?;
        loop {
            skip_ws(b, &mut pos);
            if b.get(pos) == Some(&b'}') {
                pos += 1;
                break;
            }
            let key = parse_json_str(b, &mut pos)?;
            skip_ws(b, &mut pos);
            expect_byte(b, &mut pos, b':')?;
            skip_ws(b, &mut pos);
            match key.as_str() {
                "directory" => dir = Some(parse_json_str(b, &mut pos)?),
                "file" => file = Some(parse_json_str(b, &mut pos)?),
                "command" => cmd = Some(parse_json_str(b, &mut pos)?),
                "arguments" => arguments = Some(parse_json_str_array(b, &mut pos)?),
                _ => skip_json_val(b, &mut pos)?,
            }
            skip_ws(b, &mut pos);
            if b.get(pos) == Some(&b',') {
                pos += 1;
            }
        }
        if let (Some(d), Some(f)) = (dir, file) {
            let args = arguments
                .or_else(|| cmd.as_deref().map(split_shell_command))
                .unwrap_or_default();
            out.push(CdbEntry {
                directory: PathBuf::from(d),
                file: f,
                args,
            });
        }
        skip_ws(b, &mut pos);
        if b.get(pos) == Some(&b',') {
            pos += 1;
        }
    }
    Ok(out)
}

fn skip_ws(b: &[u8], pos: &mut usize) {
    while *pos < b.len() && b[*pos].is_ascii_whitespace() {
        *pos += 1;
    }
}

fn expect_byte(b: &[u8], pos: &mut usize, want: u8) -> Result<(), String> {
    if b.get(*pos) == Some(&want) {
        *pos += 1;
        Ok(())
    } else {
        Err(format!("expected '{}' at offset {}", want as char, *pos))
    }
}

fn parse_json_str(b: &[u8], pos: &mut usize) -> Result<String, String> {
    expect_byte(b, pos, b'"')?;
    let mut out = Vec::new();
    while *pos < b.len() {
        let c = b[*pos];
        *pos += 1;
        if c == b'"' {
            return String::from_utf8(out).map_err(|e| format!("invalid UTF-8 in CDB string: {e}"));
        }
        if c == b'\\' {
            if *pos >= b.len() {
                return Err("unterminated string escape in CDB".to_string());
            }
            let esc = b[*pos];
            *pos += 1;
            match esc {
                b'"' => out.push(b'"'),
                b'\\' => out.push(b'\\'),
                b'/' => out.push(b'/'),
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'u' if *pos + 4 <= b.len() => {
                    if let Ok(hex) = std::str::from_utf8(&b[*pos..*pos + 4]) {
                        if let Ok(cp) = u32::from_str_radix(hex, 16) {
                            if let Some(ch) = char::from_u32(cp) {
                                let mut buf = [0u8; 4];
                                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                                *pos += 4;
                                continue;
                            }
                        }
                    }
                    out.push(b'u');
                }
                other => out.push(other),
            }
        } else {
            out.push(c);
        }
    }
    Err("unterminated JSON string in CDB".to_string())
}

fn parse_json_str_array(b: &[u8], pos: &mut usize) -> Result<Vec<String>, String> {
    expect_byte(b, pos, b'[')?;
    let mut out = Vec::new();
    loop {
        skip_ws(b, pos);
        if b.get(*pos) == Some(&b']') {
            *pos += 1;
            return Ok(out);
        }
        out.push(parse_json_str(b, pos)?);
        skip_ws(b, pos);
        if b.get(*pos) == Some(&b',') {
            *pos += 1;
        }
    }
}

fn skip_json_val(b: &[u8], pos: &mut usize) -> Result<(), String> {
    skip_ws(b, pos);
    match b.get(*pos) {
        Some(&b'"') => {
            let _ = parse_json_str(b, pos)?;
        }
        Some(&b'{') => {
            *pos += 1;
            loop {
                skip_ws(b, pos);
                if b.get(*pos) == Some(&b'}') {
                    *pos += 1;
                    break;
                }
                let _ = parse_json_str(b, pos)?;
                skip_ws(b, pos);
                expect_byte(b, pos, b':')?;
                skip_json_val(b, pos)?;
                skip_ws(b, pos);
                if b.get(*pos) == Some(&b',') {
                    *pos += 1;
                }
            }
        }
        Some(&b'[') => {
            *pos += 1;
            loop {
                skip_ws(b, pos);
                if b.get(*pos) == Some(&b']') {
                    *pos += 1;
                    break;
                }
                skip_json_val(b, pos)?;
                skip_ws(b, pos);
                if b.get(*pos) == Some(&b',') {
                    *pos += 1;
                }
            }
        }
        Some(_) => {
            while *pos < b.len()
                && !matches!(b[*pos], b',' | b']' | b'}' | b' ' | b'\n' | b'\r' | b'\t')
            {
                *pos += 1;
            }
        }
        None => return Err("unexpected EOF in CDB JSON".to_string()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn cdb_parses_kbuild_command_and_arguments() {
        let dir = std::env::temp_dir().join(format!("probare_cdb_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let cdb_path = dir.join("compile_commands.json");
        let json = r#"[
  {
    "directory": "/tmp/kbuild",
    "file": "arch/x86/kvm/x86.c",
    "command": "clang -nostdinc -isystem /usr/lib/clang/include -I./include -include ./include/linux/kconfig.h -D__KERNEL__ -UDEBUG -Wp,-MD,arch/x86/kvm/.x86.o.d -std=gnu11 -fno-strict-aliasing -O2 -c arch/x86/kvm/x86.c -o x86.o"
  }
]"#;
        fs::write(&cdb_path, json).expect("write cdb");
        let flags =
            load_flags_from_cdb(&cdb_path, Path::new("arch/x86/kvm/x86.c")).expect("load cdb");
        assert!(flags.nostdinc);
        assert_eq!(
            flags.system_include_dirs,
            vec![PathBuf::from("/usr/lib/clang/include")]
        );
        assert_eq!(
            flags.include_dirs,
            vec![PathBuf::from("/tmp/kbuild/./include")]
        );
        assert_eq!(
            flags.forced_includes,
            vec![PathBuf::from("/tmp/kbuild/./include/linux/kconfig.h")]
        );
        assert!(flags.defines.contains(&"__KERNEL__".to_string()));
        assert!(flags.undefines.contains(&"DEBUG".to_string()));
        assert_eq!(flags.opt_level.as_deref(), Some("-O2"));
        assert!(flags.passthrough.contains(&"-std=gnu11".to_string()));
        let _ = fs::remove_dir_all(&dir);
    }
}
