fn div_guarded(num: i8, den: i8) -> i8
    requires den != 0;
    requires !(num == -128 && den == -1);
    ensures den == 1 ==> result == num;
{
    return num / den;
}

Derivation: the division safety conditions (den != 0, not MIN / -1) are exactly the two preconditions. When den == 1, num / 1 == num.
