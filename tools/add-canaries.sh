#!/usr/bin/env sh
# Appends conformance cases 004 through 011 (canary cases).
set -e
cd "$(dirname "$0")/.."

mkdir -p conformance/cases/004_call_swap_capture
cat > conformance/cases/004_call_swap_capture/expected <<'EOF'
refuted
EOF
cat > conformance/cases/004_call_swap_capture/spec <<'EOF'
0.1.3-draft
EOF
cat > conformance/cases/004_call_swap_capture/notes.md <<'EOF'
Argument capture proving a false ensures when caller variables match callee parameter names.
EOF
cat > conformance/cases/004_call_swap_capture/program.prb <<'EOF'
fn sub(a: u8, b: u8) -> u8
requires a >= b;
ensures result == a - b;
{
    return a - b;
}

fn call_swap_capture(b: u8, a: u8) -> u8
requires b == 10;
requires a == 3;
ensures result == 0;
{
    let r: u8 = sub(b, a);
    return r;
}
EOF

mkdir -p conformance/cases/005_call_precondition_capture
cat > conformance/cases/005_call_precondition_capture/expected <<'EOF'
refuted
EOF
cat > conformance/cases/005_call_precondition_capture/spec <<'EOF'
0.1.3-draft
EOF
cat > conformance/cases/005_call_precondition_capture/notes.md <<'EOF'
Argument capture hiding a violated requires when caller variables match callee parameter names.
EOF
cat > conformance/cases/005_call_precondition_capture/program.prb <<'EOF'
fn g(a: u8, b: u8) -> u8
requires a >= b;
ensures result == a - b;
{
    return a - b;
}

fn call_precondition_capture(b: u8, a: u8) -> u8
requires b == 3;
requires a == 10;
{
    let r: u8 = g(b, a);
    return r;
}
EOF

mkdir -p conformance/cases/006_call_postcondition_used
cat > conformance/cases/006_call_postcondition_used/expected <<'EOF'
proved
EOF
cat > conformance/cases/006_call_postcondition_used/spec <<'EOF'
0.1.3-draft
EOF
cat > conformance/cases/006_call_postcondition_used/notes.md <<'EOF'
Callee postcondition used by caller to establish its own postcondition.
EOF
cat > conformance/cases/006_call_postcondition_used/program.prb <<'EOF'
fn inc(x: u8) -> u8
requires x < 255;
ensures result == x + 1;
{
    return x + 1;
}

fn call_postcondition_used(a: u8) -> u8
requires a < 100;
ensures result == a + 1;
{
    let y: u8 = inc(a);
    return y;
}
EOF

mkdir -p conformance/cases/007_loop_invariant_not_preserved
cat > conformance/cases/007_loop_invariant_not_preserved/expected <<'EOF'
refuted
EOF
cat > conformance/cases/007_loop_invariant_not_preserved/spec <<'EOF'
0.1.3-draft
EOF
cat > conformance/cases/007_loop_invariant_not_preserved/notes.md <<'EOF'
Loop invariant i <= 1 is not preserved across subsequent loop iterations.
EOF
cat > conformance/cases/007_loop_invariant_not_preserved/program.prb <<'EOF'
fn loop_invariant_not_preserved() -> u8 {
    let mut i: u8 = 0;
    while i < 10
        invariant i <= 1;
        decreases 10 - i;
    {
        i = i + 1;
    }
    return i;
}
EOF

mkdir -p conformance/cases/008_bool_variable_assignment
cat > conformance/cases/008_bool_variable_assignment/expected <<'EOF'
proved
EOF
cat > conformance/cases/008_bool_variable_assignment/spec <<'EOF'
0.1.3-draft
EOF
cat > conformance/cases/008_bool_variable_assignment/notes.md <<'EOF'
Assignment to a bool variable correctly updates verification state and establishes postcondition.
EOF
cat > conformance/cases/008_bool_variable_assignment/program.prb <<'EOF'
fn bool_variable_assignment(b: bool) -> bool
ensures result == !b;
{
    let mut r: bool = false;
    r = !b;
    return r;
}
EOF

mkdir -p conformance/cases/009_bool_variable_assignment_wrong
cat > conformance/cases/009_bool_variable_assignment_wrong/expected <<'EOF'
refuted
EOF
cat > conformance/cases/009_bool_variable_assignment_wrong/spec <<'EOF'
0.1.3-draft
EOF
cat > conformance/cases/009_bool_variable_assignment_wrong/notes.md <<'EOF'
Wrong bool assignment with zero parameters refuted by solvers and replayed with empty model.
EOF
cat > conformance/cases/009_bool_variable_assignment_wrong/program.prb <<'EOF'
fn bool_variable_assignment_wrong() -> bool
ensures result == true;
{
    let mut r: bool = true;
    r = false;
    return r;
}
EOF

mkdir -p conformance/cases/010_short_circuit_guard
cat > conformance/cases/010_short_circuit_guard/expected <<'EOF'
proved
EOF
cat > conformance/cases/010_short_circuit_guard/spec <<'EOF'
0.1.3-draft
EOF
cat > conformance/cases/010_short_circuit_guard/notes.md <<'EOF'
Short-circuit && prevents division by zero in the second operand.
EOF
cat > conformance/cases/010_short_circuit_guard/program.prb <<'EOF'
fn short_circuit_guard(a: u8) -> bool
ensures result == (a != 0 && 100 / a > 1);
{
    let b: bool = a != 0 && 100 / a > 1;
    return b;
}
EOF

mkdir -p conformance/cases/011_short_circuit_wrong_order
cat > conformance/cases/011_short_circuit_wrong_order/expected <<'EOF'
refuted
EOF
cat > conformance/cases/011_short_circuit_wrong_order/spec <<'EOF'
0.1.3-draft
EOF
cat > conformance/cases/011_short_circuit_wrong_order/notes.md <<'EOF'
Unguarded division by zero when short-circuit operands are reversed.
EOF
cat > conformance/cases/011_short_circuit_wrong_order/program.prb <<'EOF'
fn short_circuit_wrong_order(a: u8) -> bool {
    let b: bool = 100 / a > 1 && a != 0;
    return b;
}
EOF

echo "Conformance cases 004 through 011 successfully created."
