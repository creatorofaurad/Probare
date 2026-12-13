//! Canonical `.pch` v2 bundle builder and cryptographic verifier (`LPCH` 256-byte header + `tar.gz`).

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use probare_core::pch::{
    encode_solver_slot, parse_ed25519_key_text, ParsedEd25519Key, PchBugType, PchHeaderV2,
    PchVerdict, DEFAULT_DEV_SIGNING_SEED,
};
use tar::{Archive, Builder, Header};

use probare_core::sha256::sha256;

/// Input specification for sealing a `.pch` v2 certificate bundle.
#[derive(Debug, Clone)]
pub struct PchBundleSpec<'a> {
    /// Target source/IR identifier (e.g. `virtio_common.c`).
    pub target_name: &'a str,
    /// Target function name (e.g. `virtio_isr`).
    pub function_name: &'a str,
    /// Verification verdict (`Proved`, `Refuted`, or `Unknown`).
    pub verdict: PchVerdict,
    /// Canonical bug classification (`None` when `Proved`).
    pub bug_type: PchBugType,
    /// Source line number (`0` when unknown).
    pub line: u32,
    /// Loop unrolling bound `K`.
    pub k_bound: u32,
    /// Solver 1 name/version (e.g. `"z3-5.1.0"`).
    pub solver1: &'a str,
    /// Solver 2 name/version (e.g. `"cvc5-1.4.2"`).
    pub solver2: &'a str,
    /// Raw LLVM IR (`target.ll`) bytes.
    pub ll_bytes: &'a [u8],
    /// Raw SMT-LIB2 trace (`smt_trace.smt2`) bytes.
    pub smt_bytes: &'a [u8],
    /// Raw `results.json` bytes.
    pub results_json_bytes: &'a [u8],
    /// Optional standalone C crash reproducer (`exploit.c`) bytes (`None` when `Proved`).
    pub exploit_c_bytes: Option<&'a [u8]>,
    /// Optional explicit Unix timestamp (`None` uses `SystemTime::now()`).
    pub timestamp_override: Option<u64>,
    /// Optional signing key path or 64-char hex (`None` checks `PROBARE_SIGNING_KEY`, `./test_key.pem`, then dev seed).
    pub signing_key_hint: Option<&'a str>,
}

/// Verified metadata extracted from a `.pch` v2 certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPchBundle {
    /// Parsed 256-byte `LPCH` v2 header.
    pub header: PchHeaderV2,
    /// Target name extracted from `results.json` (or `<embedded>`).
    pub target_name: String,
    /// Function name extracted from `results.json` (or `<embedded>`).
    pub function_name: String,
    /// Hex-encoded 32-byte Ed25519 verifying key used to validate the signature.
    pub public_key_hex: String,
    /// Names of attached files verified inside the trailing `tar.gz` archive.
    pub verified_attachments: Vec<String>,
}

/// Resolves a 32-byte Ed25519 signing seed from an explicit hint, `PROBARE_SIGNING_KEY`,
/// `PROBARE_SIGNING_KEY_HEX`, `./test_key.pem`, or [`DEFAULT_DEV_SIGNING_SEED`].
pub fn resolve_signing_seed(hint: Option<&str>) -> Result<[u8; 32], String> {
    let candidates: [Option<String>; 3] = [
        hint.map(str::to_string),
        std::env::var("PROBARE_SIGNING_KEY").ok(),
        std::env::var("PROBARE_SIGNING_KEY_HEX").ok(),
    ];

    for cand in candidates.into_iter().flatten() {
        let trimmed = cand.trim();
        if trimmed.is_empty() {
            continue;
        }
        let p = Path::new(trimmed);
        if p.is_file() {
            let content =
                fs::read_to_string(p).map_err(|e| format!("read key '{}': {e}", p.display()))?;
            return match parse_ed25519_key_text(&content).map_err(|e| e.to_string())? {
                ParsedEd25519Key::SecretSeed(s) => Ok(s),
                ParsedEd25519Key::PublicKey(_) => Err(format!(
                    "key file '{}' is a public key, expected signing key",
                    p.display()
                )),
            };
        }
        if p.exists() {
            continue;
        }
        if trimmed.ends_with(".pem") || trimmed.ends_with(".key") {
            // Non-existent default key path in probare.toml -> fall through to default dev seed
            continue;
        }
        return match parse_ed25519_key_text(trimmed).map_err(|e| e.to_string())? {
            ParsedEd25519Key::SecretSeed(s) => Ok(s),
            ParsedEd25519Key::PublicKey(_) => {
                Err("supplied key is a public key, expected signing seed".into())
            }
        };
    }

    let default_pem = Path::new("test_key.pem");
    if default_pem.is_file() {
        if let Ok(content) = fs::read_to_string(default_pem) {
            if let Ok(ParsedEd25519Key::SecretSeed(s)) = parse_ed25519_key_text(&content) {
                return Ok(s);
            }
        }
    }

    Ok(DEFAULT_DEV_SIGNING_SEED)
}

/// Resolves a 32-byte Ed25519 [`VerifyingKey`] from an explicit `--key <file|hex>` argument.
///
/// Fails closed when `key_arg` is `None` unless `allow_dev_key` is explicitly `true`,
/// in which case it returns the public key derived from [`DEFAULT_DEV_SIGNING_SEED`].
pub fn resolve_verifying_key_strict(
    key_arg: Option<&str>,
    allow_dev_key: bool,
) -> Result<VerifyingKey, String> {
    match key_arg {
        None => {
            if allow_dev_key {
                let sk = SigningKey::from_bytes(&DEFAULT_DEV_SIGNING_SEED);
                return Ok(sk.verifying_key());
            }
            Err(
                "verifying key required: pass an explicit --key <file|hex> (or opt in to --allow-dev-key for development builds)"
                    .to_string(),
            )
        }
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err("verifying key argument must not be empty".to_string());
            }
            let p = Path::new(trimmed);
            if p.is_file() {
                let text = fs::read_to_string(p)
                    .map_err(|e| format!("failed reading key '{}': {e}", p.display()))?;
                return verifying_key_from_text(
                    &text,
                    p.extension().and_then(|e| e.to_str()) == Some("pub"),
                );
            }
            verifying_key_from_text(trimmed, true)
        }
    }
}

/// Resolves a 32-byte Ed25519 [`VerifyingKey`] strictly from an explicit `--key <file|hex>` argument,
/// accepting public keys (`test_key.pub`), private keys (`test_key.pem` — derives public key),
/// or 64-character hex public keys.
///
/// Fails closed when `key_arg` is `None` or blank (never silently falls back to
/// [`DEFAULT_DEV_SIGNING_SEED`]).
pub fn resolve_verifying_key(key_arg: Option<&str>) -> Result<VerifyingKey, String> {
    resolve_verifying_key_strict(key_arg, false)
}

fn verifying_key_from_text(text: &str, treat_hex_as_public: bool) -> Result<VerifyingKey, String> {
    let trimmed = text.trim();
    if !trimmed.contains("-----BEGIN ") && treat_hex_as_public {
        if let Some(bytes) = probare_core::pch::decode_hex_32(trimmed) {
            return VerifyingKey::from_bytes(&bytes)
                .map_err(|e| format!("invalid Ed25519 public key bytes: {e}"));
        }
    }
    match parse_ed25519_key_text(trimmed).map_err(|e| e.to_string())? {
        ParsedEd25519Key::PublicKey(pk) => {
            VerifyingKey::from_bytes(&pk).map_err(|e| format!("invalid Ed25519 public key: {e}"))
        }
        ParsedEd25519Key::SecretSeed(seed) => Ok(SigningKey::from_bytes(&seed).verifying_key()),
    }
}

fn append_tar_entry<W: std::io::Write>(
    builder: &mut Builder<W>,
    name: &str,
    data: &[u8],
) -> Result<(), String> {
    let mut header = Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    header.set_cksum();
    builder
        .append_data(&mut header, name, data)
        .map_err(|e| format!("tar append '{name}' failed: {e}"))
}

/// Builds and signs a `.pch` v2 file (`256-byte LPCH header` + `tar.gz` of attached artifacts).
pub fn write_pch_v2_bundle(
    spec: &PchBundleSpec<'_>,
    out_path: &Path,
) -> Result<PchHeaderV2, String> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed creating '{}': {e}", parent.display()))?;
        }
    }

    let seed = resolve_signing_seed(spec.signing_key_hint)?;
    let signing_key = SigningKey::from_bytes(&seed);

    let ll_sha256 = sha256(spec.ll_bytes);
    let smt_sha256 = sha256(spec.smt_bytes);
    let results_sha256 = sha256(spec.results_json_bytes);
    let exploit_sha256 = match (spec.verdict, spec.exploit_c_bytes) {
        (PchVerdict::Proved, _) => [0u8; 32],
        (_, Some(code)) => sha256(code),
        (_, None) => [0u8; 32],
    };

    let timestamp = match spec.timestamp_override {
        Some(ts) => ts,
        None => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    };

    let mut header = PchHeaderV2 {
        verdict: spec.verdict as u8,
        bug_type: spec.bug_type.to_field_bytes(),
        line: spec.line,
        k_bound: spec.k_bound,
        solver1: encode_solver_slot(spec.solver1),
        solver2: encode_solver_slot(spec.solver2),
        ll_sha256,
        smt_sha256,
        results_sha256,
        exploit_sha256,
        timestamp,
        ..PchHeaderV2::default()
    };

    let unsigned = header.to_bytes();
    header.signature = signing_key
        .sign(&unsigned[..PchHeaderV2::SIGNED_LEN])
        .to_bytes();
    let header_bytes = header.to_bytes();

    // Build deterministic tar.gz trailer
    let mut tar_gz_buf = Vec::new();
    {
        let enc = GzEncoder::new(&mut tar_gz_buf, Compression::best());
        let mut tar_builder = Builder::new(enc);
        append_tar_entry(&mut tar_builder, "target.ll", spec.ll_bytes)?;
        append_tar_entry(&mut tar_builder, "smt_trace.smt2", spec.smt_bytes)?;
        append_tar_entry(&mut tar_builder, "results.json", spec.results_json_bytes)?;
        if spec.verdict != PchVerdict::Proved {
            if let Some(exploit_bytes) = spec.exploit_c_bytes {
                append_tar_entry(&mut tar_builder, "exploit.c", exploit_bytes)?;
            }
        }
        let gz = tar_builder
            .into_inner()
            .map_err(|e| format!("tar finish failed: {e}"))?;
        gz.finish()
            .map_err(|e| format!("gzip finish failed: {e}"))?;
    }

    let mut full_bytes = Vec::with_capacity(PchHeaderV2::SIZE + tar_gz_buf.len());
    full_bytes.extend_from_slice(&header_bytes);
    full_bytes.extend_from_slice(&tar_gz_buf);

    fs::write(out_path, &full_bytes)
        .map_err(|e| format!("failed writing '{}': {e}", out_path.display()))?;

    Ok(header)
}

fn extract_json_string_field(json_str: &str, key: &str) -> Option<String> {
    let pattern = format!("\"{key}\"");
    let idx = json_str.find(&pattern)?;
    let rest = &json_str[idx + pattern.len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    let stripped = after_colon.strip_prefix('"')?;
    let mut val = String::new();
    let mut escaped = false;
    for ch in stripped.chars() {
        if escaped {
            val.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(val);
        } else {
            val.push(ch);
        }
    }
    None
}

/// Verifies a `.pch` v2 file on disk against an explicit Ed25519 key (`--key <file|hex>`),
/// checking both the 256-byte `LPCH` header signature and SHA-256 digests of all required
/// `tar.gz` artifacts. Fails closed if `key_arg` is `None`.
pub fn verify_pch_v2_bundle(
    pch_path: &Path,
    key_arg: Option<&str>,
) -> Result<VerifiedPchBundle, String> {
    verify_pch_v2_bundle_with_options(pch_path, key_arg, false)
}

/// Verifies a `.pch` v2 file on disk with explicit control over whether the public
/// development key (`DEFAULT_DEV_SIGNING_SEED`) is allowed when `key_arg` is `None`.
pub fn verify_pch_v2_bundle_with_options(
    pch_path: &Path,
    key_arg: Option<&str>,
    allow_dev_key: bool,
) -> Result<VerifiedPchBundle, String> {
    let raw =
        fs::read(pch_path).map_err(|e| format!("failed reading '{}': {e}", pch_path.display()))?;
    let header = PchHeaderV2::parse_from_bytes(&raw).map_err(|e| e.to_string())?;

    let verifying_key = resolve_verifying_key_strict(key_arg, allow_dev_key)?;
    let sig = Signature::from_bytes(&header.signature);
    verifying_key
        .verify(&raw[..PchHeaderV2::SIGNED_LEN], &sig)
        .map_err(|e| format!("Ed25519 signature verification failed: {e}"))?;

    let mut target_name = "<embedded>".to_string();
    let mut function_name = "<embedded>".to_string();
    let mut verified_attachments = Vec::new();

    if raw.len() == PchHeaderV2::SIZE {
        if header.ll_sha256 != [0u8; 32]
            || header.smt_sha256 != [0u8; 32]
            || header.results_sha256 != [0u8; 32]
            || header.exploit_sha256 != [0u8; 32]
        {
            return Err("missing tar.gz artifact payload for non-zero header digest".to_string());
        }
    } else {
        let trailer = &raw[PchHeaderV2::SIZE..];
        let gz = GzDecoder::new(trailer);
        let mut archive = Archive::new(gz);
        let mut seen: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        {
            let entries = archive
                .entries()
                .map_err(|e| format!("corrupted .pch tar.gz payload: {e}"))?;
            for entry_res in entries {
                let mut entry = entry_res.map_err(|e| format!("invalid tar entry: {e}"))?;
                let entry_name = entry
                    .path()
                    .map_err(|e| format!("invalid tar entry path: {e}"))?
                    .to_string_lossy()
                    .into_owned();
                let mut buf = Vec::new();
                entry
                    .read_to_end(&mut buf)
                    .map_err(|e| format!("failed reading attached '{entry_name}': {e}"))?;
                if seen.insert(entry_name.clone(), buf).is_some() {
                    return Err(format!(
                        "duplicate tar entry '{entry_name}' in .pch archive"
                    ));
                }
            }
        }
        let mut gz = archive.into_inner();
        let mut drain = Vec::new();
        gz.read_to_end(&mut drain)
            .map_err(|e| format!("corrupted .pch gzip trailer: {e}"))?;

        for (name, expected) in [
            ("target.ll", &header.ll_sha256),
            ("smt_trace.smt2", &header.smt_sha256),
            ("results.json", &header.results_sha256),
        ] {
            let Some(bytes) = seen.get(name) else {
                return Err(format!(
                    "missing required artifact '{name}' in .pch tar.gz payload"
                ));
            };
            let actual = sha256(bytes);
            if &actual != expected {
                return Err(format!(
                    "SHA-256 mismatch for attached '{name}': expected {}, got {}",
                    hex::encode(expected),
                    hex::encode(actual)
                ));
            }
            verified_attachments.push(name.to_string());
        }

        if let Some(res_bytes) = seen.get("results.json") {
            let res_str = String::from_utf8_lossy(res_bytes);
            if let Some(t) = extract_json_string_field(&res_str, "target") {
                target_name = t;
            }
            if let Some(f) = extract_json_string_field(&res_str, "function") {
                function_name = f;
            }
        }

        if header.exploit_sha256 != [0u8; 32] {
            let Some(exp_bytes) = seen.get("exploit.c") else {
                return Err(
                    "header commits non-zero exploit_sha256 but exploit.c is missing from archive"
                        .into(),
                );
            };
            let actual = sha256(exp_bytes);
            if actual != header.exploit_sha256 {
                return Err(format!(
                    "SHA-256 mismatch for attached 'exploit.c': expected {}, got {}",
                    hex::encode(header.exploit_sha256),
                    hex::encode(actual)
                ));
            }
            verified_attachments.push("exploit.c".to_string());
        }
    }

    Ok(VerifiedPchBundle {
        header,
        target_name,
        function_name,
        public_key_hex: hex::encode(verifying_key.to_bytes()),
        verified_attachments,
    })
}
