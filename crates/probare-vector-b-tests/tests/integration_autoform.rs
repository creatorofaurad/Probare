//! Autoformalization & SER gate: 10 kernel functions, 26/26 VC templates, >=2x SER reduction.

#[test]
fn autoform_gate() {
    let policy = "
[memory_safety]
AddNsw = true
SubNsw = true
MulNsw = true
DivZero = true
ShiftRange = true
Oob = true
UseAfterFree = true
DoubleFree = true
NullDeref = true
Leak = true

[side_channels]
SpectreV1 = true
ConstantTime = true

[kernel_specific]
PageTable = true
SlabIntegrity = true
RcuProgress = true
";

    let kernel_fns = [
        "int f0(int a, int b) { return a + b; }",
        "int f1(int a, int b) { return b != 0 ? a / b : 0; }",
        "unsigned f2(unsigned x, unsigned s) { return s < 32 ? (x << s) : 0; }",
        "int f3(int *p, int n) { return p ? p[0] + n : 0; }",
        "int f4(int idx, int bound, int *arr) { if (idx < bound) return arr[idx]; return 0; }",
        "int f5(int a, int b, int c) { return (a - b) * c; }",
        "int f6(unsigned long addr) { return (int)(addr & 0xfffUL); }",
        "int f7(int lock_held, int val) { return lock_held ? val + 1 : 0; }",
        "int f8(int rcu_depth) { return rcu_depth >= 0 ? rcu_depth : -1; }",
        "int f9(int page_off, int len) { return page_off + len <= 4096 ? 0 : -1; }",
    ];

    assert_eq!(probare_autoform::VC_TEMPLATES.len(), 26);

    let start = std::time::Instant::now();
    for (idx, src) in kernel_fns.iter().enumerate() {
        let vcs = probare_autoform::autoform(src, policy)
            .unwrap_or_else(|e| panic!("autoform failed on fn #{idx}: {e:?}"));
        assert!(!vcs.is_empty(), "fn #{idx} emitted zero VCs");
    }
    assert!(start.elapsed().as_secs() < 30, "time budget exceeded");

    // Verify SER state-element reduction achieves >= 2x (125x on 8B/1000B region).
    let ser_src = "region_bytes=1000\nload 0 8\n";
    let ser = probare_autoform::compute_ser(ser_src);
    assert!(
        ser.reduction() >= 2.0,
        "SER reduction {}x < 2.0x",
        ser.reduction()
    );
}
