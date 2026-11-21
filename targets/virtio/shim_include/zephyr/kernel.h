#ifndef ZEPHYR_SHIM_KERNEL_H_
#define ZEPHYR_SHIM_KERNEL_H_

#include <errno.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef uintptr_t stack_data_t;

struct k_spinlock {
    uint8_t locked;
};

typedef uint32_t k_spinlock_key_t;

struct k_stack {
    stack_data_t *base;
    stack_data_t *next;
    stack_data_t *top;
};

typedef struct {
    int64_t ticks;
} k_timeout_t;

#define K_NO_WAIT ((k_timeout_t){0})
#define K_FOREVER ((k_timeout_t){-1})
#define K_TIMEOUT_EQ(a, b) ((a).ticks == (b).ticks)
#define IS_POWER_OF_TWO(x) (((x) != 0U) && (((x) & ((x) - 1U)) == 0U))
#define KB(x) (((size_t)(x)) << 10)

void *k_aligned_alloc(size_t align, size_t size);
void k_free(void *ptr);
uintptr_t k_mem_phys_addr(void *virt);
k_spinlock_key_t k_spin_lock(struct k_spinlock *l);
void k_spin_unlock(struct k_spinlock *l, k_spinlock_key_t key);
int k_stack_alloc_init(struct k_stack *stack, uint32_t num_entries);
int k_stack_cleanup(struct k_stack *stack);
int k_stack_push(struct k_stack *stack, stack_data_t data);
int k_stack_pop(struct k_stack *stack, stack_data_t *data, k_timeout_t timeout);

#endif
