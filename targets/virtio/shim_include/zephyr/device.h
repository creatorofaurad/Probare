#ifndef ZEPHYR_SHIM_DEVICE_H_
#define ZEPHYR_SHIM_DEVICE_H_

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifndef __subsystem
#define __subsystem
#endif

struct device {
    const char *name;
    const void *config;
    const void *api;
    void *data;
};

#endif
