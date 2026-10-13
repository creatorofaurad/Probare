fn weak(n: u8) -> u8
    requires n <= 10;
    ensures result == n;
{
    let mut i: u8 = 0;
    while i < n
        invariant i <= 10;
        decreases 10 - i;
    {
        i = i + 1;
    }
    return i;
}

Derivation: the program is correct: for every n <= 10 it returns n. The invariant i <= 10 is true and inductive, but too weak to prove the postcondition. At loop exit the verifier only knows i >= n and i <= 10, which permits i = 10 with n = 3, so result == n is not entailed. The solver finds that state (SAT). The real execution from any n <= 10 returns n, so replay from the model's parameter n can never confirm a violation. Expected: possible_violation.
