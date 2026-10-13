fn get(a: [u32; 4], i: u64) -> u32
{
    return a[i];
}

Derivation: valid indices are 0..3. Any i >= 4 is out of bounds. i is unsigned, so no negative indices.
