#ifndef ZEPHYR_SHIM_SYS_BYTEORDER_H_
#define ZEPHYR_SHIM_SYS_BYTEORDER_H_

#include <stdint.h>

#if defined(BIG_ENDIAN_HOST) || (__BYTE_ORDER__ == __ORDER_BIG_ENDIAN__)
static inline uint16_t sys_cpu_to_le16(uint16_t val) { return __builtin_bswap16(val); }
static inline uint16_t sys_le16_to_cpu(uint16_t val) { return __builtin_bswap16(val); }
static inline uint32_t sys_cpu_to_le32(uint32_t val) { return __builtin_bswap32(val); }
static inline uint32_t sys_le32_to_cpu(uint32_t val) { return __builtin_bswap32(val); }
#else
static inline uint16_t sys_cpu_to_le16(uint16_t val) { return val; }
static inline uint16_t sys_le16_to_cpu(uint16_t val) { return val; }
static inline uint32_t sys_cpu_to_le32(uint32_t val) { return val; }
static inline uint32_t sys_le32_to_cpu(uint32_t val) { return val; }
#endif

#endif
