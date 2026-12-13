float pairwise_sum(const float* a, int n) {
    float sum = 0.0f;
    #pragma clang loop vectorize(enable)
    for (int i = 0; i < n; i++) sum += a[i];
    return sum;
}
