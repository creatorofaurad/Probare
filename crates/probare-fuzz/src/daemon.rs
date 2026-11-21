//! Unix-domain socket daemon (`PROBARE_IPC_V2`) solving stuck branches for `libprobare_mutator.so`.
//!
//! Wire Protocol (little-endian over `AF_UNIX` `SOCK_STREAM`):
//! - Client request header: `[1 byte msg_type][8 byte LE u64 length][payload]`
//!   - `0x01` (`OP_GET_SEEDS`): Server replies `[u32 count_le]` + `count * ([u64 len_le][bytes])`.
//!   - `0x02` (`OP_SOLVE_STUCK`): Client sends current input; server selects next `UNKNOWN`
//!     block round-robin, solves its path constraint with Z3 via `tokio::spawn`, and replies
//!     `[u64 solved_len_le][solved_bytes]` (`0` when all `UNKNOWN` blocks are exhausted).
//!   - `0x03` (`OP_QUEUE_FILTER`): Client sends queue entry path; server replies `1` (accept) or `0` (reject).
//!   - `0xFF` (`OP_SHUTDOWN`): Server initiates graceful shutdown and closes socket.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Notify;

use crate::map::{ProbareMap, VerdictStatus};
use crate::seeds::{solve_smt_to_seed, FuzzSeed};

/// IPC message type: request initial Z3-cracked seed pool.
pub const OP_GET_SEEDS: u8 = 0x01;
/// IPC message type: request Z3 solution for next blocking `UNKNOWN` branch.
pub const OP_SOLVE_STUCK: u8 = 0x02;
/// IPC message type: ask whether to keep a candidate AFL++ queue entry.
pub const OP_QUEUE_FILTER: u8 = 0x03;
/// IPC message type: shut down the daemon cleanly.
pub const OP_SHUTDOWN: u8 = 0xFF;

const MAX_IPC_PAYLOAD: usize = 16 * 1024 * 1024;

/// Handle to a running background Unix-socket daemon.
pub struct DaemonHandle {
    shutdown: Arc<Notify>,
    socket_path: PathBuf,
    join: tokio::task::JoinHandle<()>,
}

impl DaemonHandle {
    /// Signals the daemon to shut down, awaits task completion, and removes the socket file.
    pub async fn stop(self) {
        self.shutdown.notify_waiters();
        let _ = self.join.await;
        let _ = fs::remove_file(&self.socket_path);
    }
}

fn read_parent_pid() -> Option<u32> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            return rest.trim().parse::<u32>().ok();
        }
    }
    None
}

fn parent_still_alive(initial_ppid: Option<u32>) -> bool {
    let Some(expected) = initial_ppid else {
        return true;
    };
    if expected <= 1 {
        return true;
    }
    Path::new(&format!("/proc/{expected}")).exists()
}

/// Spawns the asynchronous Probare IPC Unix-socket server on `socket_path`.
pub fn spawn_fuzz_daemon(
    socket_path: &Path,
    map: ProbareMap,
    seeds: Vec<FuzzSeed>,
) -> Result<DaemonHandle> {
    if socket_path.exists() {
        let _ = fs::remove_file(socket_path);
    }
    if let Some(parent) = socket_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let listener = UnixListener::bind(socket_path)
        .with_context(|| format!("failed to bind Unix socket '{}'", socket_path.display()))?;

    let seed_bytes_pool: Arc<Vec<Vec<u8>>> = Arc::new(
        seeds
            .iter()
            .filter_map(|s| hex::decode(&s.input_hex).ok())
            .collect(),
    );
    let shared_map = Arc::new(map);
    let cursor = Arc::new(AtomicUsize::new(0));
    let shutdown = Arc::new(Notify::new());
    let shutdown_loop = Arc::clone(&shutdown);
    let sock_owned = socket_path.to_path_buf();
    let sock_cleanup = socket_path.to_path_buf();
    let initial_ppid = read_parent_pid();

    let join = tokio::spawn(async move {
        let mut watchdog = tokio::time::interval(Duration::from_secs(2));
        watchdog.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                _ = shutdown_loop.notified() => {
                    break;
                }
                _ = watchdog.tick() => {
                    if !parent_still_alive(initial_ppid) {
                        tracing::info!("parent process exited; shutting down probare-fuzz daemon");
                        break;
                    }
                }
                accept_res = listener.accept() => {
                    let Ok((stream, _)) = accept_res else {
                        break;
                    };
                    let map_c = Arc::clone(&shared_map);
                    let seeds_c = Arc::clone(&seed_bytes_pool);
                    let cur_c = Arc::clone(&cursor);
                    let shut_c = Arc::clone(&shutdown_loop);
                    tokio::spawn(async move {
                        let _ = handle_client(stream, map_c, seeds_c, cur_c, shut_c).await;
                    });
                }
            }
        }
        let _ = fs::remove_file(&sock_cleanup);
    });

    Ok(DaemonHandle {
        shutdown,
        socket_path: sock_owned,
        join,
    })
}

async fn handle_client(
    mut stream: UnixStream,
    map: Arc<ProbareMap>,
    seeds: Arc<Vec<Vec<u8>>>,
    cursor: Arc<AtomicUsize>,
    shutdown: Arc<Notify>,
) -> Result<()> {
    let unknown_indices: Arc<Vec<usize>> = Arc::new(
        map.blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| b.verdict == VerdictStatus::Unknown && b.path_constraint.is_some())
            .map(|(i, _)| i)
            .collect(),
    );

    loop {
        let mut hdr = [0u8; 9];
        if stream.read_exact(&mut hdr).await.is_err() {
            break;
        }
        let msg_type = hdr[0];
        let mut len_bytes = [0u8; 8];
        len_bytes.copy_from_slice(&hdr[1..9]);
        let payload_len_u64 = u64::from_le_bytes(len_bytes);
        if payload_len_u64 > (MAX_IPC_PAYLOAD as u64) {
            break;
        }
        let payload_len = payload_len_u64 as usize;
        let mut payload = vec![0u8; payload_len];
        if payload_len > 0 && stream.read_exact(&mut payload).await.is_err() {
            break;
        }

        match msg_type {
            OP_GET_SEEDS => {
                let count = seeds.len().min(128) as u32;
                stream.write_all(&count.to_le_bytes()).await?;
                for seed in seeds.iter().take(count as usize) {
                    let slen = seed.len() as u64;
                    stream.write_all(&slen.to_le_bytes()).await?;
                    stream.write_all(seed).await?;
                }
                stream.flush().await?;
            }
            OP_SOLVE_STUCK => {
                // Bounded round-robin over UNKNOWN blocks; once all UNKNOWN blocks
                // have been solved across passes (up to 4 salts per block), return 0-length.
                let max_steps = unknown_indices.len().saturating_mul(4);
                let step = cursor.fetch_add(1, Ordering::Relaxed);
                if unknown_indices.is_empty() || step >= max_steps {
                    stream.write_all(&0u64.to_le_bytes()).await?;
                    stream.flush().await?;
                    continue;
                }

                let blk_idx = unknown_indices[step % unknown_indices.len()];
                let salt = ((step / unknown_indices.len()) as u32).wrapping_add(1);
                let map_for_solve = Arc::clone(&map);
                let payload_clone = payload;

                let solved = tokio::spawn(async move {
                    let smt = map_for_solve.blocks[blk_idx].path_constraint.as_deref()?;
                    solve_smt_to_seed(smt, &map_for_solve, salt, Duration::from_secs(5))
                        .await
                        .ok()
                        .flatten()
                        .map(|(mut b, _)| {
                            if payload_clone.len() > b.len() {
                                b.extend_from_slice(&payload_clone[b.len()..]);
                            }
                            b
                        })
                })
                .await
                .ok()
                .flatten();

                if let Some(bytes) = solved {
                    let len = bytes.len() as u64;
                    stream.write_all(&len.to_le_bytes()).await?;
                    stream.write_all(&bytes).await?;
                } else {
                    stream.write_all(&0u64.to_le_bytes()).await?;
                }
                stream.flush().await?;
            }
            OP_QUEUE_FILTER => {
                let path_str = String::from_utf8_lossy(&payload);
                let keep = should_keep_queue_entry(Path::new(path_str.as_ref()), &map);
                stream.write_all(&[u8::from(keep)]).await?;
                stream.flush().await?;
            }
            OP_SHUTDOWN => {
                shutdown.notify_waiters();
                break;
            }
            _ => break,
        }
    }

    Ok(())
}

/// Rejects empty queue files or inputs known to terminate on 100% `PROVED` early-exit guards.
pub fn should_keep_queue_entry(path: &Path, map: &ProbareMap) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return true;
    };
    if bytes.is_empty() {
        return false;
    }
    if map.unknown_block_ids.is_empty() && map.refuted_block_ids.is_empty() {
        return false;
    }
    if map.function == "virtio_isr" && bytes.len() >= 8 && (bytes[6] & 0x03) == 0 {
        return false;
    }
    true
}
