# 460_oob_unguarded

`int a[4]; a[i]=0; return a[i];` with i a free parameter and no guard:
the `getelementptr inbounds` emits an OobGep obligation `0 <= i < 4`, which is
refuted for arbitrary i => refuted (T8 spec test 1, D5).
