/*
 * Probare AFL++ Custom Mutator Bridge (libprobare_mutator.so)
 *
 * Build standalone:
 *   gcc -shared -O2 -fPIC -Wall -Wextra -Werror \
 *     -o libprobare_mutator.so probare_mutator.c -lpthread
 *
 * Wire Protocol (PROBARE_IPC_V2, little-endian over AF_UNIX SOCK_STREAM):
 *   Client request: [uint8_t msg_type][uint64_t payload_len_le][payload...]
 *   - 0x01 OP_GET_SEEDS    -> [uint32_t count_le] + count * ([uint64_t len_le][bytes])
 *   - 0x02 OP_SOLVE_STUCK  -> [uint64_t solved_len_le][solved_bytes] (0 if exhausted)
 *   - 0x03 OP_QUEUE_FILTER -> [uint8_t accept] (1 = accept, 0 = reject)
 *   - 0xFF OP_SHUTDOWN     -> server closes cleanly
 */

#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <pthread.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <sys/un.h>
#include <unistd.h>

#define PROBARE_MAX_SEEDS       128U
#define PROBARE_MAX_SEED_BYTES  (1024ULL * 1024ULL)
#define PROBARE_DEFAULT_STUCK   500U

#define OP_GET_SEEDS    ((uint8_t)0x01U)
#define OP_SOLVE_STUCK  ((uint8_t)0x02U)
#define OP_QUEUE_FILTER ((uint8_t)0x03U)
#define OP_SHUTDOWN     ((uint8_t)0xFFU)

#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0
#endif

typedef struct {
    pthread_mutex_t lock;
    int sock_fd;
    char socket_path[108];
    uint8_t *seed_pool[PROBARE_MAX_SEEDS];
    size_t seed_pool_len[PROBARE_MAX_SEEDS];
    uint32_t seed_count;
    uint32_t seed_idx;
    uint32_t stuck_threshold;
    uint32_t iter_since_new_edge;
    uint64_t rng_state;
    uint8_t *mut_buf;
    size_t mut_cap;
} probare_mutator_t;

static int write_exact_fd(int fd, const void *buf, size_t len) {
    const uint8_t *p = (const uint8_t *)buf;
    size_t remaining = len;
    while (remaining > 0U) {
        ssize_t n = send(fd, p, remaining, MSG_NOSIGNAL);
        if (n < 0) {
            if (errno == EINTR) {
                continue;
            }
            return -1;
        }
        if (n == 0) {
            return -1;
        }
        p += (size_t)n;
        remaining -= (size_t)n;
    }
    return 0;
}

static int read_exact_fd(int fd, void *buf, size_t len) {
    uint8_t *p = (uint8_t *)buf;
    size_t remaining = len;
    while (remaining > 0U) {
        ssize_t n = recv(fd, p, remaining, 0);
        if (n < 0) {
            if (errno == EINTR) {
                continue;
            }
            return -1;
        }
        if (n == 0) {
            return -1;
        }
        p += (size_t)n;
        remaining -= (size_t)n;
    }
    return 0;
}

static void encode_u64_le(uint8_t out[8], uint64_t v) {
    for (size_t i = 0U; i < 8U; i++) {
        out[i] = (uint8_t)((v >> (i * 8U)) & 0xFFULL);
    }
}

static uint64_t decode_u64_le(const uint8_t in[8]) {
    uint64_t v = 0ULL;
    for (size_t i = 0U; i < 8U; i++) {
        v |= ((uint64_t)in[i]) << (i * 8U);
    }
    return v;
}

static uint32_t decode_u32_le(const uint8_t in[4]) {
    return ((uint32_t)in[0])
         | (((uint32_t)in[1]) << 8)
         | (((uint32_t)in[2]) << 16)
         | (((uint32_t)in[3]) << 24);
}

static int send_frame_header(int fd, uint8_t msg_type, uint64_t payload_len) {
    uint8_t hdr[9];
    hdr[0] = msg_type;
    encode_u64_le(&hdr[1], payload_len);
    return write_exact_fd(fd, hdr, sizeof(hdr));
}

static uint8_t *ensure_mut_buf(probare_mutator_t *st, size_t needed) {
    if (needed == 0U) {
        needed = 1U;
    }
    if (st->mut_cap >= needed && st->mut_buf != NULL) {
        return st->mut_buf;
    }
    uint8_t *nb = (uint8_t *)realloc(st->mut_buf, needed);
    if (!nb) {
        return NULL;
    }
    st->mut_buf = nb;
    st->mut_cap = needed;
    return st->mut_buf;
}

static void disconnect_daemon(probare_mutator_t *st) {
    if (st->sock_fd >= 0) {
        close(st->sock_fd);
        st->sock_fd = -1;
    }
}

static uint64_t next_rand64(probare_mutator_t *st) {
    uint64_t x = st->rng_state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    st->rng_state = x;
    return x;
}

void *afl_custom_init(void *afl, unsigned int seed) {
    (void)afl;

    probare_mutator_t *st = (probare_mutator_t *)calloc(1U, sizeof(*st));
    if (!st) {
        return NULL;
    }
    if (pthread_mutex_init(&st->lock, NULL) != 0) {
        free(st);
        return NULL;
    }

    st->sock_fd = -1;
    st->stuck_threshold = PROBARE_DEFAULT_STUCK;
    st->rng_state = ((uint64_t)seed << 32) ^ 0x9E3779B97F4A7C15ULL;
    if (st->rng_state == 0ULL) {
        st->rng_state = 0xCAFEBABE12345678ULL;
    }

    const char *stuck_env = getenv("PROBARE_STUCK_THRESHOLD");
    if (stuck_env && stuck_env[0] != '\0') {
        unsigned long v = strtoul(stuck_env, NULL, 10);
        if (v > 0UL && v <= 1000000UL) {
            st->stuck_threshold = (uint32_t)v;
        }
    }

    const char *sock_path = getenv("PROBARE_FUZZ_SOCKET");
    if (!sock_path || sock_path[0] == '\0') {
        return st;
    }
    size_t sp_len = strlen(sock_path);
    if (sp_len >= sizeof(st->socket_path)) {
        sp_len = sizeof(st->socket_path) - 1U;
    }
    memcpy(st->socket_path, sock_path, sp_len);
    st->socket_path[sp_len] = '\0';

    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) {
        return st;
    }

    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    size_t copy_sun = sp_len;
    if (copy_sun >= sizeof(addr.sun_path)) {
        copy_sun = sizeof(addr.sun_path) - 1U;
    }
    memcpy(addr.sun_path, st->socket_path, copy_sun);
    addr.sun_path[copy_sun] = '\0';

    if (connect(fd, (const struct sockaddr *)&addr, sizeof(addr)) != 0) {
        close(fd);
        return st;
    }
    st->sock_fd = fd;

    /* Request initial Z3-cracked seed pool (0x01) */
    if (send_frame_header(st->sock_fd, OP_GET_SEEDS, 0ULL) != 0) {
        disconnect_daemon(st);
        return st;
    }

    uint8_t count_buf[4];
    if (read_exact_fd(st->sock_fd, count_buf, sizeof(count_buf)) != 0) {
        disconnect_daemon(st);
        return st;
    }
    uint32_t raw_count = decode_u32_le(count_buf);
    uint32_t count = (raw_count > PROBARE_MAX_SEEDS) ? PROBARE_MAX_SEEDS : raw_count;

    uint32_t loaded = 0U;
    for (uint32_t i = 0U; i < count; i++) {
        uint8_t len_buf[8];
        if (read_exact_fd(st->sock_fd, len_buf, sizeof(len_buf)) != 0) {
            disconnect_daemon(st);
            break;
        }
        uint64_t slen = decode_u64_le(len_buf);
        if (slen == 0ULL || slen > PROBARE_MAX_SEED_BYTES) {
            disconnect_daemon(st);
            break;
        }
        uint8_t *sbuf = (uint8_t *)malloc((size_t)slen);
        if (!sbuf) {
            disconnect_daemon(st);
            break;
        }
        if (read_exact_fd(st->sock_fd, sbuf, (size_t)slen) != 0) {
            free(sbuf);
            disconnect_daemon(st);
            break;
        }
        st->seed_pool[loaded] = sbuf;
        st->seed_pool_len[loaded] = (size_t)slen;
        loaded++;
    }
    if (raw_count > PROBARE_MAX_SEEDS) {
        /* Remaining unconsumed seed frames would desync subsequent RPC replies. */
        disconnect_daemon(st);
    }
    st->seed_count = loaded;
    st->seed_idx = 0U;
    return st;
}

size_t afl_custom_fuzz(
    void *data_ptr,
    uint8_t *buf,
    size_t buf_size,
    uint8_t **out_buf,
    uint8_t *add_buf,
    size_t add_buf_size,
    size_t max_size
) {
    (void)add_buf;
    (void)add_buf_size;

    if (!data_ptr || !out_buf) {
        return 0U;
    }
    probare_mutator_t *st = (probare_mutator_t *)data_ptr;
    pthread_mutex_lock(&st->lock);
    *out_buf = buf;

    /* Strategy 1: Drain Probare's Z3-cracked seed pool first */
    while (st->seed_idx < st->seed_count) {
        uint32_t idx = st->seed_idx++;
        size_t slen = st->seed_pool_len[idx];
        if (slen > 0U && slen <= max_size) {
            uint8_t *dst = ensure_mut_buf(st, slen);
            if (!dst) {
                pthread_mutex_unlock(&st->lock);
                return 0U;
            }
            memcpy(dst, st->seed_pool[idx], slen);
            *out_buf = dst;
            pthread_mutex_unlock(&st->lock);
            return slen;
        }
    }

    /* Strategy 2: If stuck, query daemon (if connected) or fall back to pure random */
    st->iter_since_new_edge++;
    if (st->iter_since_new_edge >= st->stuck_threshold) {
        st->iter_since_new_edge = 0U;
        if (st->sock_fd >= 0) {
            uint64_t send_len = (buf == NULL)
                ? 0ULL
                : (((uint64_t)buf_size > PROBARE_MAX_SEED_BYTES)
                    ? PROBARE_MAX_SEED_BYTES
                    : (uint64_t)buf_size);
            if (send_frame_header(st->sock_fd, OP_SOLVE_STUCK, send_len) != 0 ||
                (send_len > 0ULL && write_exact_fd(st->sock_fd, buf, (size_t)send_len) != 0)) {
                disconnect_daemon(st);
            } else {
                uint8_t rlen_buf[8];
                if (read_exact_fd(st->sock_fd, rlen_buf, sizeof(rlen_buf)) != 0) {
                    disconnect_daemon(st);
                } else {
                    uint64_t solved_len = decode_u64_le(rlen_buf);
                    if (solved_len > 0ULL && solved_len <= PROBARE_MAX_SEED_BYTES) {
                        uint8_t *dst = ensure_mut_buf(st, (size_t)solved_len);
                        if (!dst || read_exact_fd(st->sock_fd, dst, (size_t)solved_len) != 0) {
                            disconnect_daemon(st);
                        } else {
                            size_t final_len = ((size_t)solved_len <= max_size) ? (size_t)solved_len : max_size;
                            *out_buf = dst;
                            pthread_mutex_unlock(&st->lock);
                            return final_len;
                        }
                    }
                }
            }
        } else if (buf != NULL && buf_size > 0U && max_size > 0U) {
            /* Daemon unavailable fallback: pure deterministic pseudo-random byte flip */
            size_t copy_len = (buf_size <= max_size) ? buf_size : max_size;
            uint8_t *dst = ensure_mut_buf(st, copy_len);
            if (dst) {
                memcpy(dst, buf, copy_len);
                uint64_t r = next_rand64(st);
                dst[(size_t)(r % (uint64_t)copy_len)] ^= (uint8_t)(((r >> 16) & 0xFEULL) | 1ULL);
                *out_buf = dst;
                pthread_mutex_unlock(&st->lock);
                return copy_len;
            }
        }
    }

    /* Strategy 3: Otherwise return 0 and let AFL++ built-in mutators handle it */
    pthread_mutex_unlock(&st->lock);
    return 0U;
}

uint32_t afl_custom_fuzz_count(void *data_ptr, const uint8_t *buf, size_t buf_size) {
    (void)data_ptr;
    (void)buf;
    (void)buf_size;
    return 1U;
}

uint8_t afl_custom_queue_get(void *data_ptr, const uint8_t *filename) {
    if (!data_ptr || !filename) {
        return 1U;
    }
    probare_mutator_t *st = (probare_mutator_t *)data_ptr;
    pthread_mutex_lock(&st->lock);
    st->iter_since_new_edge = 0U;
    if (st->sock_fd < 0) {
        pthread_mutex_unlock(&st->lock);
        return 1U;
    }

    size_t fn_len = strlen((const char *)filename);
    if (fn_len == 0U || fn_len > 4096U) {
        pthread_mutex_unlock(&st->lock);
        return 1U;
    }

    if (send_frame_header(st->sock_fd, OP_QUEUE_FILTER, (uint64_t)fn_len) != 0 ||
        write_exact_fd(st->sock_fd, filename, fn_len) != 0) {
        disconnect_daemon(st);
        pthread_mutex_unlock(&st->lock);
        return 1U;
    }

    uint8_t decision = 1U;
    if (read_exact_fd(st->sock_fd, &decision, 1U) != 0) {
        disconnect_daemon(st);
        pthread_mutex_unlock(&st->lock);
        return 1U;
    }
    pthread_mutex_unlock(&st->lock);
    return decision ? 1U : 0U;
}

void afl_custom_deinit(void *data_ptr) {
    if (!data_ptr) {
        return;
    }
    probare_mutator_t *st = (probare_mutator_t *)data_ptr;
    pthread_mutex_lock(&st->lock);
    if (st->sock_fd >= 0) {
        const char *shutdown_env = getenv("PROBARE_MUTATOR_SEND_SHUTDOWN");
        if (shutdown_env && shutdown_env[0] == '1') {
            (void)send_frame_header(st->sock_fd, OP_SHUTDOWN, 0ULL);
        }
        disconnect_daemon(st);
    }
    for (uint32_t i = 0U; i < st->seed_count; i++) {
        free(st->seed_pool[i]);
    }
    free(st->mut_buf);
    pthread_mutex_unlock(&st->lock);
    pthread_mutex_destroy(&st->lock);
    free(st);
}
