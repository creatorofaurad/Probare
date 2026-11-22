#ifndef PROBARE_CASTLE_SHIM_H
#define PROBARE_CASTLE_SHIM_H

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern uint64_t __probare_taint_user(void);

/* Unbounded `gets(s)` writes an attacker-chosen input length into `s` (CWE-787) */
static inline __attribute__((always_inline)) char *
__probare_gets(char *s) {
    size_t attacker_len = (size_t)__probare_taint_user();
    s[attacker_len] = '\0';
    return s;
}

#undef gets
#define gets(s) __probare_gets((s))

#endif /* PROBARE_CASTLE_SHIM_H */
