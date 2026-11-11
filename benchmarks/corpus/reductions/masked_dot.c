float masked_dot(const float* a, const float* b, const int* m, int n) {
    float acc = 0.0f;
    #pragma clang loop vectorize(enable)
    for (int i = 0; i < n; i++) {
        if (m[i]) acc += a[i] * b[i];
    }
    return acc;
}
