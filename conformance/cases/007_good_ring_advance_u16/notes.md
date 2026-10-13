fn ring_advance(head: u16, size: u16) -> u16
    requires size > 0;
    requires head < size;
    ensures result < size;
    ensures head + 1 < size ==> result == head + 1;
{
    let next: u16 = head + 1;
    let mut out: u16 = 0;
    if next == size { out = 0; } else { out = next; }
    return out;
}

Derivation: head < size <= 65535, so head <= 65534 and head + 1 does not overflow. If next == size then out = 0 < size (size > 0). Else next != size and next = head + 1 <= size, so next < size. If head + 1 < size then next != size, so out = head + 1.
