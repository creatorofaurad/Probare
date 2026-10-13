fn get2(a: [u32; 4], i: u64) -> u32
requires a[0] == 7;
{
    return a[i];
}

Derivation: valid indices 0..3; a[0]==7 is satisfiable, so any i >= 4 is a real out-of-bounds read. Here `a` appears in the formula, so it must come from the model (no defaulting) -- this guards the "referenced" path.
