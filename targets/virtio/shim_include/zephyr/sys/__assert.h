#ifndef ZEPHYR_SHIM_SYS_ASSERT_H_
#define ZEPHYR_SHIM_SYS_ASSERT_H_

#include <stdlib.h>

#define __ASSERT(test, fmt, ...) \
    do { if (!(test)) { abort(); } } while (0)

#endif
