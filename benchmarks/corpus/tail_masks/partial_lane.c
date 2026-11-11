#ifndef N
#define N 7
#endif
void partial_lane(float* dst, int len) {
    int bound = len - (len % 16) + N;
    #pragma clang loop vectorize(enable)
    for (int i = 0; i < bound && i < len; i++) dst[i] += 1.0f;
}
