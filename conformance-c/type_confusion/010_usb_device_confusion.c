#include <stdint.h>

struct dev_node {
    uint64_t kobj_id;
};

struct usb_interface {
    uint64_t intf_num;
    struct dev_node dev; /* offset 8 */
};

struct usb_device {
    uint64_t bus_num;
    uint64_t port_num;
    struct dev_node dev; /* offset 16 */
};

extern void *kmem_cache_alloc_typed(uint32_t slab_type_id, uint64_t obj_size);
extern void *__probare_container_of(const void *ptr, uint32_t target_tid, uint32_t field_tid, uint64_t offset);

/* 010: UNCONTAINED-style USB slab confusion: kmem_cache_alloc allocates struct usb_interface (tid 2),
 * but driver downcasts embedded dev_node to struct usb_device (tid 3, offset 16).
 * Expected: REFUTED (TypeConfusion) */
int usb_device_confusion(void) {
    /* tid 2 = struct.usb_interface */
    struct usb_interface *intf = (struct usb_interface *)kmem_cache_alloc_typed(2U, sizeof(struct usb_interface));
    /* Downcast to tid 3 = struct.usb_device (dev_node tid 1 at offset 16) */
    struct usb_device *udev = (struct usb_device *)__probare_container_of(&intf->dev, 3U, 1U, 16ULL);
    return (udev != 0) ? 1 : 0;
}
