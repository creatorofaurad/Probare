fn add(a: i32, b: i32) -> i32
{
    return a + b;
}

Derivation: a = 2147483647, b = 1 gives 2147483648 > i32::MAX. Many models exist (and negative-overflow models), so no cex line.
