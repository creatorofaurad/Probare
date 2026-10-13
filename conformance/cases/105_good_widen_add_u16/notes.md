fn widen_add(a: u8, b: u8) -> u16
    ensures result >= (a as u16);
    ensures result <= 510;
{
    return (a as u16) + (b as u16);
}

Derivation: a, b in [0, 255], so the sum is in [0, 510] and fits u16 (max 65535), so no overflow. Sum >= a because b >= 0. Sum <= 510.
