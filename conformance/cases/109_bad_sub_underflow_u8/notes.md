fn dec(x: u8) -> u8
{
    return x - 1;
}

Derivation: x = 0 gives 0 - 1 = -1, outside [0, 255]. For x >= 1 the subtraction is safe. So the only counterexample is x == 0.
