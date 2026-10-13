fn sat_sub_u8(a: u8, b: u8) -> u8
    ensures result <= a;
{
    let mut out: u8 = 0;
    if a >= b { out = a - b; } else { out = 0; }
    return out;
}

Derivation: in the then-branch a >= b, so a - b does not underflow and a - b <= a. In the else-branch result 0 <= a for unsigned a. All obligations hold.
