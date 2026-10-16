# 462_uninit

`return a[2];` reads a byte never written since alloca: the Uninit obligation
(written flag == 1) is refuted => refuted (T8 spec test 3).
