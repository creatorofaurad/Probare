# Case 222: value copy semantics

Function `copy_sem(arr: [u8; 4], v: u8) -> u8` tests value semantics of arrays.
`b` is initialized as a copy of `arr`: `let mut b: [u8; 4] = arr;`.
Then element 0 of `b` is overwritten: `b[0] = v;`.
Under value copy semantics, mutating `b` does not alter `arr`.
Therefore `arr[0]` remains equal to its initial value `42`.
The function returns `arr[0]` and ensures `result == 42`.
Outcome: proved, exit 0.
