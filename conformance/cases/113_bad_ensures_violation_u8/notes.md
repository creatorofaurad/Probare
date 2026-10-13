fn inc(x: u8) -> u8
    requires x < 255;
    ensures result == x;
{
    return x + 1;
}

Derivation: for every x < 255, x + 1 does not overflow and equals x + 1, which is never equal to x. The postcondition is false for EVERY valid input, so every model is a real violation. Risk note: this is a postcondition violation, not a runtime error. It only becomes refuted if the reference interpreter checks ensures at function exit. If the tool reports possible_violation, that is a finding: the interpreter does not check postconditions. STOP and report it. Do not edit expected.
