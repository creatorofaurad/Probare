fn count_to(n: u8) -> u8
    requires n <= 100;
    ensures result == n;
{
    let mut i: u8 = 0;
    while i < n
        invariant i <= n;
        decreases n - i;
    {
        i = i + 1;
    }
    return i;
}

Derivation: initiation: i = 0 <= n. Consecution: i < n and i <= n imply i + 1 <= n; i + 1 does not overflow since i < n <= 100 < 255. Measure n - i: no underflow because invariant gives i <= n; it strictly decreases by 1 each iteration and stays >= 0. Exit: not (i < n) and i <= n imply i == n, so result == n.
