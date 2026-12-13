/*
 * Formal Verification Harness: Zephyr RTOS v4.4.2 — virtio_isr()
 * Target: drivers/virtio/virtio_common.c & drivers/virtio/virtqueue.c @ tag v4.4.2
 *
 * Post-CVE-2026-13212 state:
 *   1. `if (chain_head >= vq->num)` guard added at virtio_common.c:37-42
 *      -> PASSES Assertion 1 (`g_accepted_chain_head < vq->num`).
 *   2. Missing in-flight chain tracking bitmap & callback clearing (#122029)
 *      STILL PRESENT -> FAILS Assertion 2 (duplicate entries in free_desc_stack).
 *   3. Byte-swapped host ring subscripts (`idx_le`, `curr_le`) & 32->16-bit
 *      `used->ring[].id` truncation (#122559) STILL PRESENT:
 *      - On Big-Endian (`-DBIG_ENDIAN_HOST`), `chain_head = 1` passes `< vq->num`
 *        then indexes `vq->desc[0x0100]` OOB!
 *      - On Little-Endian, `chain_head = 0x00010000` truncates to `0 < vq->num`!
 */

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef SELF_TEST
#include <assert.h>
#define VERIFIER_ASSERT(cond) assert(cond)
#define VERIFIER_ASSUME(cond) do { if (!(cond)) return; } while (0)
#elif defined(PROBARE_LLVM)
#define VERIFIER_ASSERT(cond) do { if (!(cond)) __builtin_unreachable(); } while (0)
#define VERIFIER_ASSUME(cond) do { if (!(cond)) __builtin_unreachable(); } while (0)
#else
extern void __VERIFIER_error(void) __attribute__((noreturn));
extern void __VERIFIER_assume(int cond);
#define VERIFIER_ASSERT(cond) do { if (!(cond)) __VERIFIER_error(); } while (0)
#define VERIFIER_ASSUME(cond) __VERIFIER_assume((cond) ? 1 : 0)
#endif

extern uint32_t __verifier_nondet_u32(void);
extern uint16_t __verifier_nondet_u16(void);

/* --- Endianness conversion matching <zephyr/sys/byteorder.h> --- */
#if defined(BIG_ENDIAN_HOST) || (__BYTE_ORDER__ == __ORDER_BIG_ENDIAN__)
static inline uint16_t sys_cpu_to_le16(uint16_t v) { return __builtin_bswap16(v); }
static inline uint16_t sys_le16_to_cpu(uint16_t v) { return __builtin_bswap16(v); }
static inline uint32_t sys_cpu_to_le32(uint32_t v) { return __builtin_bswap32(v); }
static inline uint32_t sys_le32_to_cpu(uint32_t v) { return __builtin_bswap32(v); }
#else
static inline uint16_t sys_cpu_to_le16(uint16_t v) { return v; }
static inline uint16_t sys_le16_to_cpu(uint16_t v) { return v; }
static inline uint32_t sys_cpu_to_le32(uint32_t v) { return v; }
static inline uint32_t sys_le32_to_cpu(uint32_t v) { return v; }
#endif

/* --- Faithful Zephyr VirtIO & Kernel Stack Definitions (v4.4.2) --- */
#define VQ_NUM                                8U
#define VIRTQ_DESC_F_NEXT                     1U
#define VIRTQ_DESC_F_WRITE                    2U
#define VIRTIO_QUEUE_INTERRUPT                1U
#define VIRTIO_DEVICE_CONFIGURATION_INTERRUPT 2U
#define ENOMEM                                12
#define LOG_ERR(...)                          do { } while (0)

typedef uintptr_t stack_data_t;

struct k_spinlock {
	uint8_t dummy;
};

/* Models Zephyr struct k_stack (kernel/stack.c:130-141) */
struct k_stack {
	stack_data_t *base;
	stack_data_t *next;
	stack_data_t *top;
};

static inline int k_stack_push(struct k_stack *stack, stack_data_t data)
{
	if (stack->next == stack->top) {
		return -ENOMEM;
	}
	*stack->next = data;
	stack->next++;
	return 0;
}

struct virtq_desc {
	uint64_t addr;
	uint32_t len;
	uint16_t flags;
	uint16_t next;
};

struct virtq_avail_storage {
	uint16_t flags;
	uint16_t idx;
	uint16_t ring[VQ_NUM];
};

struct virtq_used_elem {
	uint32_t id;
	uint32_t len;
};

struct virtq_used {
	uint16_t flags;
	uint16_t idx;
	struct virtq_used_elem ring[];
};

/* Concrete global backing storage for flexible-array struct virtq_used */
struct virtq_used_storage {
	uint16_t flags;
	uint16_t idx;
	struct virtq_used_elem ring[VQ_NUM];
};

typedef void (*virtq_receive_callback)(void *opaque, uint32_t used_len);

struct virtq_receive_callback_entry {
	virtq_receive_callback cb;
	void *opaque;
};

struct virtq {
	struct k_spinlock lock;
	uint16_t num;
	struct virtq_desc *desc;
	struct virtq_avail_storage *avail;
	struct virtq_used *used;
	uint16_t last_used_idx;
	struct k_stack free_desc_stack;
	uint16_t free_desc_n;
	struct virtq_receive_callback_entry *recv_cbs;
};

struct device;

struct virtio_driver_api {
	struct virtq *(*get_virtqueue)(const struct device *dev, uint16_t queue_idx);
};

struct device {
	const struct virtio_driver_api *api;
};

static inline struct virtq *virtio_get_virtqueue(const struct device *dev, uint16_t queue_idx)
{
	const struct virtio_driver_api *api = dev->api;

	return api->get_virtqueue(dev, queue_idx);
}

/* --- Global VirtIO State & Used Ring Array --- */
struct virtq_used_storage g_used_ring;
struct virtq_desc g_desc_table[VQ_NUM];
struct virtq_avail_storage g_avail_ring;
struct virtq_receive_callback_entry g_recv_cbs[VQ_NUM];
stack_data_t g_free_desc_stack_buf[VQ_NUM];
struct virtq g_vq;

/* Ghost observation state tracking the chain_head accepted past validation */
static bool g_chain_accepted;
static uint16_t g_accepted_chain_head;
static uint32_t g_cb_invocations;

static void dummy_recv_cb(void *opaque, uint32_t used_len)
{
	(void)opaque;
	(void)used_len;
	g_cb_invocations++;
}

static struct virtq *harness_get_virtqueue(const struct device *dev, uint16_t queue_idx)
{
	(void)dev;
	return (queue_idx == 0U) ? &g_vq : NULL;
}

static const struct virtio_driver_api g_virtio_api = {
	.get_virtqueue = harness_get_virtqueue,
};

static const struct device g_virtio_dev = {
	.api = &g_virtio_api,
};

/* --- Exact Callee from drivers/virtio/virtqueue.c:184-188 (v4.4.2) --- */
void virtq_add_free_desc(struct virtq *v, uint16_t desc_idx)
{
	k_stack_push(&v->free_desc_stack, desc_idx);
	v->free_desc_n++;
}

/* --- Exact Target from drivers/virtio/virtio_common.c:15-84 (v4.4.2) --- */
void virtio_isr(const struct device *dev, uint8_t isr_status, uint16_t virtqueue_count)
{
	if (isr_status & VIRTIO_QUEUE_INTERRUPT) {
		for (int i = 0; i < virtqueue_count; i++) {
			struct virtq *vq = virtio_get_virtqueue(dev, i);
			uint16_t used_idx = sys_le16_to_cpu(vq->used->idx);

			while (vq->last_used_idx != used_idx) {
				uint16_t idx = vq->last_used_idx % vq->num;
				uint16_t idx_le = sys_cpu_to_le16(idx);
				uint16_t chain_head_le = vq->used->ring[idx_le].id;
				uint16_t chain_head = sys_le16_to_cpu(chain_head_le);
				uint32_t used_len = sys_le32_to_cpu(
					vq->used->ring[idx_le].len
				);

				/*
				 * CVE-2026-13212 fix added in v4.4.2 (lines 37-42):
				 */
				if (chain_head >= vq->num) {
					LOG_ERR("invalid used ring id %u (num %u)",
						chain_head, vq->num);
					vq->last_used_idx++;
					continue;
				}

				/* Ghost record of chain_head accepted past bounds check */
				g_chain_accepted = true;
				g_accepted_chain_head = chain_head;

				struct virtq_receive_callback_entry cbe =
					vq->recv_cbs[chain_head];

				uint16_t next = chain_head;
				bool last = false;

				while (!last) {
					uint16_t curr = next;
					uint16_t curr_le = sys_cpu_to_le16(curr);

					next = vq->desc[curr_le].next;
					last = !(vq->desc[curr_le].flags & VIRTQ_DESC_F_NEXT);
					virtq_add_free_desc(vq, curr);
				}

				vq->last_used_idx++;

				if (cbe.cb) {
					cbe.cb(cbe.opaque, used_len);
				}
			}
		}
	}
	if (isr_status & VIRTIO_DEVICE_CONFIGURATION_INTERRUPT) {
		LOG_ERR("device configuration change interrupt is currently unsupported");
	}
}

/*
 * Symbolic Verification Entrypoint
 * Free variables:
 *   - chain_head : untrusted used-ring descriptor ID written by device
 *   - idx        : untrusted used->idx head written by device
 *   - len        : untrusted used-ring byte length written by device
 */
void harness_verify_virtio_isr(uint32_t chain_head, uint16_t idx, uint32_t len)
{
	/* Bound device ring advance to 1..=2 completions (fits within K=8 unwind bound) */
	VERIFIER_ASSUME(idx >= 1U && idx <= 2U);

	/*
	 * Initialize virtqueue of size VQ_NUM = 8:
	 *   - Descriptors 0..3: submitted & in-flight (1-descriptor chains, flags = WRITE)
	 *   - Descriptors 4..7: currently free on free_desc_stack (sp = 4)
	 */
	g_vq.num = VQ_NUM;
	g_vq.desc = g_desc_table;
	g_vq.avail = &g_avail_ring;
	g_vq.used = (struct virtq_used *)&g_used_ring;
	g_vq.recv_cbs = g_recv_cbs;
	g_vq.last_used_idx = 0U;

	g_vq.free_desc_stack.base = g_free_desc_stack_buf;
	g_vq.free_desc_stack.next = g_free_desc_stack_buf;
	g_vq.free_desc_stack.top = g_free_desc_stack_buf + VQ_NUM;
	g_vq.free_desc_n = 0U;

	for (uint16_t d = 0; d < VQ_NUM; d++) {
		g_desc_table[d].addr = 0x10000ULL + ((uint64_t)d * 0x1000ULL);
		g_desc_table[d].len = 4096U;
		g_desc_table[d].flags = sys_cpu_to_le16(VIRTQ_DESC_F_WRITE);
		g_desc_table[d].next = 0U;

		if (d < 4U) {
			/* Chains 0..3 were submitted via virtq_add_buffer_chain() */
			g_recv_cbs[d].cb = dummy_recv_cb;
			g_recv_cbs[d].opaque = NULL;
		} else {
			/* Descriptors 4..7 remain on free_desc_stack */
			g_recv_cbs[d].cb = NULL;
			g_recv_cbs[d].opaque = NULL;
			virtq_add_free_desc(&g_vq, d);
		}
	}

	g_chain_accepted = false;
	g_accepted_chain_head = 0U;
	g_cb_invocations = 0U;

	/* Device writes symbolic completion entries into shared global used ring */
	g_used_ring.flags = 0U;
	g_used_ring.idx = sys_cpu_to_le16(idx);
	for (uint16_t slot = 0; slot < VQ_NUM; slot++) {
		g_used_ring.ring[slot].id = sys_cpu_to_le32(chain_head);
		g_used_ring.ring[slot].len = sys_cpu_to_le32(len);
	}

	/* Invoke target ISR */
	virtio_isr(&g_virtio_dev, VIRTIO_QUEUE_INTERRUPT, 1U);

	/*
	 * PROPERTY 1 (CVE-2026-13212): Every accepted chain_head must be < vq->num.
	 * Expected on v4.4.2: PASS (chain_head >= 8 is skipped at virtio_common.c:37).
	 */
	if (g_chain_accepted) {
		VERIFIER_ASSERT(g_accepted_chain_head < g_vq.num);
	}

	/*
	 * PROPERTY 2 (#122029): No duplicate descriptor indices in free_desc_stack.
	 * Expected on v4.4.2: FAIL (unpatched in v4.4.2!)
	 *   - Witness A (unsubmitted/already-free ID): idx = 1, chain_head = 4
	 *   - Witness B (duplicate in-flight ID):      idx = 2, chain_head = 0
	 */
	size_t depth = (size_t)(g_vq.free_desc_stack.next - g_vq.free_desc_stack.base);
	for (size_t i = 0; i < depth; i++) {
		for (size_t j = i + 1U; j < depth; j++) {
			VERIFIER_ASSERT(g_free_desc_stack_buf[i] != g_free_desc_stack_buf[j]);
		}
	}
}

#ifndef NO_MAIN
int main(void)
{
#ifdef SELF_TEST_CVE_2026_13212
	/* On v4.4.2, chain_head=8 is safely rejected by the CVE fix; only test Property 1 */
	harness_verify_virtio_isr(8U, 1U, 64U);
#elif defined(SELF_TEST_ISSUE_122029)
	/* On v4.4.2, duplicate chain_head=0 across idx=2 STILL aborts Property 2! */
	harness_verify_virtio_isr(0U, 2U, 64U);
#else
	uint32_t sym_chain_head = __verifier_nondet_u32();
	uint16_t sym_idx = __verifier_nondet_u16();
	uint32_t sym_len = __verifier_nondet_u32();
	harness_verify_virtio_isr(sym_chain_head, sym_idx, sym_len);
#endif
	return 0;
}
#endif
