fn div(a: i32, b: i32) -> i32
{
    return a / b;
}

Derivation: b = 0 divides by zero. Also a = -2147483648 with b = -1 overflows. Either model is valid, so no cex line.
