void sparse_write(float* dst, const float* src, const int* m, int n) {
    #pragma clang loop vectorize(enable)
    for (int i = 0; i < n; i++) {
        if (m[i]) dst[i] = src[i];
    }
}
