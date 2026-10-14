# Case 209: call result unused but violates callee precondition

Callee `check_val(x: u8)` requires `x < 50`.
Caller `unused_call_bad(a: u8)` requires `a == 100`.
Caller invokes `check_val(a)` and binds result to `dummy`, returning `a`.
Even though the return value `a` is not affected by `dummy`, the call site obligation for `check_val` requires `a < 50`.
Since `a == 100`, this precondition fails: `100 < 50` is false.
Outcome: refuted, exit 10.
