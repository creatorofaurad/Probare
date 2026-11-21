//! End-to-end integration tests for `probare-fuzz` on Zephyr RTOS VirtIO (`virtio_isr`)
//! and one-command `audit_target_c` (`PROVED` and `REFUTED` outcomes).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use probare_core::pch::PchHeaderV2;
use probare_fuzz::config::{FuzzConfig, EXIT_PROVED, EXIT_REFUTED};
use probare_fuzz::daemon::spawn_fuzz_daemon;
use probare_fuzz::map::{build_map_with_includes, VerdictStatus};
use probare_fuzz::pch_fuzz::verify_fuzz_pch;
use probare_fuzz::run::audit_target_c;
use probare_fuzz::seeds::synthesize_seeds;

fn workspace_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot resolve workspace root".into())
}

fn zephyr_includes(root: &Path) -> Vec<PathBuf> {
    vec![
        root.join("targets/virtio/shim_include"),
        root.join("targets/zephyr-v4.4.2/include"),
        root.join("targets/zephyr-v4.4.2/drivers/virtio"),
    ]
}

fn current_rss_kb() -> u64 {
    let Ok(status) = fs::read_to_string("/proc/self/status") else {
        return 0;
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let digits: String = rest
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(kb) = digits.parse::<u64>() {
                return kb;
            }
        }
    }
    0
}

#[tokio::test]
async fn test_zephyr_virtio_map_and_seeds() -> Result<(), Box<dyn std::error::Error>> {
    let root = workspace_root()?;
    let work_dir = tempfile::tempdir()?;

    let slice_c = root.join("targets/virtio/virtio_isr_verify.c");
    let map_v441 = build_map_with_includes(
        &slice_c.to_string_lossy(),
        "virtio_isr_v441",
        8,
        &[],
        Some(work_dir.path()),
    )
    .await?;

    assert!(map_v441.total_blocks >= 4);
    assert!(!map_v441.pruned_block_ids.is_empty());
    assert!(!map_v441.refuted_block_ids.is_empty());
    assert!(!map_v441.unknown_block_ids.is_empty());

    let upstream_c = root.join("targets/zephyr-v4.4.2/drivers/virtio/virtio_common.c");
    let incs = zephyr_includes(&root);
    let map_upstream = build_map_with_includes(
        &upstream_c.to_string_lossy(),
        "virtio_isr",
        4,
        &incs,
        Some(work_dir.path()),
    )
    .await?;

    assert_eq!(
        map_upstream.pruned_block_ids.len()
            + map_upstream.unknown_block_ids.len()
            + map_upstream.refuted_block_ids.len(),
        map_upstream.total_blocks
    );
    assert!(map_upstream
        .blocks
        .iter()
        .any(|b| b.verdict == VerdictStatus::Proved));
    assert!(map_upstream
        .blocks
        .iter()
        .any(|b| b.verdict == VerdictStatus::Unknown));

    let seeds_dir = work_dir.path().join("seeds");
    let seeds = synthesize_seeds(&map_upstream, &seeds_dir).await?;
    assert!(!seeds.is_empty());
    assert!(seeds_dir.join("seeds_manifest.json").is_file());
    for s in &seeds {
        assert!(seeds_dir
            .join(format!("seed_{:04}.bin", s.block_id))
            .is_file());
    }

    let hwm_kb = current_rss_kb();
    assert!(
        hwm_kb < 256 * 1024,
        "VmHWM={hwm_kb} kB exceeded 256 MB memory ceiling"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_mutator_daemon_ipc_v2_protocol() -> Result<(), Box<dyn std::error::Error>> {
    let root = workspace_root()?;
    let work_dir = tempfile::tempdir()?;

    let mutator_c = root.join("crates/probare-fuzz/mutator/probare_mutator.c");
    let mutator_so = work_dir.path().join("libprobare_mutator.so");
    let status = Command::new("gcc")
        .args(["-shared", "-O2", "-fPIC", "-Wall", "-Wextra", "-Werror"])
        .arg(&mutator_c)
        .arg("-o")
        .arg(&mutator_so)
        .arg("-lpthread")
        .status()?;
    assert!(
        status.success(),
        "gcc failed compiling libprobare_mutator.so"
    );

    let upstream_c = root.join("targets/zephyr-v4.4.2/drivers/virtio/virtio_common.c");
    let incs = zephyr_includes(&root);
    let map = build_map_with_includes(
        &upstream_c.to_string_lossy(),
        "virtio_isr",
        2,
        &incs,
        Some(work_dir.path()),
    )
    .await?;
    let seeds_dir = work_dir.path().join("seeds");
    let seeds = synthesize_seeds(&map, &seeds_dir).await?;

    let sock_path = work_dir.path().join("ipc_v2.sock");
    let daemon = spawn_fuzz_daemon(&sock_path, map, seeds)?;

    let q_pruned = work_dir.path().join("queue_pruned.bin");
    let q_active = work_dir.path().join("queue_active.bin");
    let dead_bytes = vec![0u8; 32];
    let mut live_bytes = vec![0u8; 32];
    live_bytes[6] = 1;
    fs::write(&q_pruned, &dead_bytes)?;
    fs::write(&q_active, &live_bytes)?;

    let driver_c = work_dir.path().join("test_mutator_driver.c");
    fs::write(
        &driver_c,
        r#"
#include <assert.h>
#include <stddef.h>
#include <stdint.h>

extern void *afl_custom_init(void *afl, unsigned int seed);
extern size_t afl_custom_fuzz(
    void *data, uint8_t *buf, size_t buf_size, uint8_t **out_buf,
    uint8_t *add_buf, size_t add_buf_size, size_t max_size
);
extern uint32_t afl_custom_fuzz_count(void *data, const uint8_t *buf, size_t buf_size);
extern uint8_t afl_custom_queue_get(void *data, const uint8_t *filename);
extern void afl_custom_deinit(void *data);

int main(int argc, char **argv) {
    assert(argc == 3);
    void *st = afl_custom_init(NULL, 1337U);
    assert(st != NULL);
    assert(afl_custom_fuzz_count(st, NULL, 0) == 1U);

    uint8_t dummy[32] = {0};
    uint8_t *out = NULL;
    size_t got_any = 0;
    size_t solved_stuck = 0;
    for (int i = 0; i < 48; i++) {
        size_t n = afl_custom_fuzz(st, dummy, sizeof(dummy), &out, NULL, 0, 4096);
        if (n > 0 && out != NULL) {
            got_any++;
            if (i >= 24) { solved_stuck = n; }
        }
    }
    assert(got_any > 0);
    assert(solved_stuck >= 32);

    assert(afl_custom_queue_get(st, (const uint8_t *)argv[1]) == 0U);
    assert(afl_custom_queue_get(st, (const uint8_t *)argv[2]) == 1U);

    afl_custom_deinit(st);
    return 0;
}
"#,
    )?;

    let driver_bin = work_dir.path().join("test_mutator_driver");
    let link_status = Command::new("gcc")
        .args(["-O2", "-Wall", "-Wextra", "-Werror"])
        .arg(&driver_c)
        .arg(&mutator_so)
        .arg(format!("-Wl,-rpath,{}", work_dir.path().display()))
        .arg("-lpthread")
        .arg("-o")
        .arg(&driver_bin)
        .status()?;
    assert!(link_status.success());

    let run_out = tokio::process::Command::new(&driver_bin)
        .arg(&q_pruned)
        .arg(&q_active)
        .env("PROBARE_FUZZ_SOCKET", &sock_path)
        .env("PROBARE_STUCK_THRESHOLD", "1")
        .output()
        .await?;
    assert!(run_out.status.success());

    daemon.stop().await;
    Ok(())
}

#[tokio::test]
async fn test_end_to_end_audit_triage_and_pch_v2() -> Result<(), Box<dyn std::error::Error>> {
    let root = workspace_root()?;
    let work_dir = tempfile::tempdir()?;

    // 1. Test PROVED Outcome A via one-command `audit_target_c` on `clamp_safe`
    let c_fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c_audit_target.c");
    let proved_out = work_dir.path().join("audit_proved");
    let proved_cfg = FuzzConfig {
        func_name: "clamp_safe".to_string(),
        k: 4,
        fuzz_time_secs: 2,
        output_dir: proved_out.display().to_string(),
        ..FuzzConfig::default()
    };
    let proved_res = audit_target_c(&proved_cfg, &c_fixture).await?;
    assert_eq!(proved_res.session.exit_code, EXIT_PROVED);
    assert!(!proved_res.pch_files.is_empty());
    let proved_pch_summary = verify_fuzz_pch(Path::new(&proved_res.pch_files[0]), None)?;
    assert_eq!(proved_pch_summary.verdict, "PROVED");

    // 2. Test REFUTED Outcome B via `audit_target_c` on Zephyr v4.4.2 `virtio_isr`
    let zephyr_c = root.join("targets/zephyr-v4.4.2/drivers/virtio/virtio_common.c");
    let refuted_out = work_dir.path().join("audit_zephyr");
    let refuted_cfg = FuzzConfig {
        func_name: "virtio_isr".to_string(),
        k: 4,
        fuzz_time_secs: 4,
        afl_path: "nonexistent-afl-use-native".to_string(),
        explicit_afl: false,
        output_dir: refuted_out.display().to_string(),
        ..FuzzConfig::default()
    };
    let refuted_res = audit_target_c(&refuted_cfg, &zephyr_c).await?;
    assert_eq!(refuted_res.session.exit_code, EXIT_REFUTED);
    assert!(refuted_res.session.confirmed_crashes >= 1);
    assert!(!refuted_res.pch_files.is_empty());

    let pch_path = PathBuf::from(&refuted_res.pch_files[0]);
    let raw_pch = fs::read(&pch_path)?;
    assert!(
        raw_pch.len() > PchHeaderV2::SIZE,
        ".pch v2 bundle must contain 256-byte LPCH header + tar.gz attachments"
    );
    let summary = verify_fuzz_pch(&pch_path, None)?;
    assert_eq!(summary.verdict, "REFUTED");
    assert_eq!(summary.function, "virtio_isr");

    // Bit-flip tamper check on signed 256-byte header
    let tampered_pch = work_dir.path().join("tampered.pch");
    let mut bad = raw_pch;
    bad[60] ^= 0x01;
    fs::write(&tampered_pch, bad)?;
    assert!(verify_fuzz_pch(&tampered_pch, None).is_err());

    Ok(())
}
