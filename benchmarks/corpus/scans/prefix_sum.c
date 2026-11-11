void prefix_sum(const int* in, int* out, int n) {
    int acc = 0;
    #pragma clang loop vectorize(disable)
    for (int i = 0; i < n; i++) {
        acc += in[i];
        out[i] = acc;
    }
}
