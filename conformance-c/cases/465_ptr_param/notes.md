# 465_ptr_param

Dereferenced pointer parameter `int *p` with no size contract is modeled in the
monolithic memory encoding with a symbolic buffer size `f.0.size : BitVec(64)`.
Because the caller may pass a 0-byte / unallocated buffer, `p[0]` (`4` bytes at
offset `0`) refutes the `Oob` obligation (`f.0.size = 0` confirmed by replay).
