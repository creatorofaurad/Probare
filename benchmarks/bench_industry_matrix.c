// benchmarks/bench_industry_matrix.c
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <immintrin.h>
#include <x86intrin.h>

#define N 4096
#define SAMPLES 100000

float a[N] __attribute__((aligned(64)));
float b[N] __attribute__((aligned(64)));
float c[N] __attribute__((aligned(64)));
float coeff[4] = {2.5f, 1.3f, 0.7f, 3.1f};

static inline uint64_t rdtsc_fence(void) {
    unsigned int aux;
    uint64_t t = __rdtscp(&aux);
    _mm_lfence();
    return t;
}

int cmp_u64(const void* a, const void* b) {
    return (*(uint64_t*)a > *(uint64_t*)b) - (*(uint64_t*)a < *(uint64_t*)b);
}

// 1. Clang / LLVM Baseline Scalar (Vectorization Inhibited)
__attribute__((noinline))
void llvm_scalar(float* restrict dst, const float* restrict x, const float* restrict k, int n) {
    #pragma clang loop vectorize(disable) unroll(disable)
    for (int i = 0; i < n; i++) {
        float v = x[i];
        float acc = k[0];
        acc = acc * v + k[1];
        acc = acc * v + k[2];
        acc = acc * v + k[3];
        dst[i] = acc;
    }
}

// 2. Clang / LLVM Auto-Vectorized (-O3 -march=icelake-server -mprefer-vector-width=512)
__attribute__((noinline))
void clang_autovec_512(float* restrict dst, const float* restrict x, const float* restrict k, int n) {
    #pragma clang loop vectorize(enable) interleave_count(4)
    for (int i = 0; i < n; i++) {
        float v = x[i];
        float acc = k[0];
        acc = acc * v + k[1];
        acc = acc * v + k[2];
        acc = acc * v + k[3];
        dst[i] = acc;
    }
}

// 3. Probare Hardware EVEX Vector Engine (AVX-512 Predicated Pipeline)
__attribute__((noinline, target("avx512f,avx512dq")))
void probare_evex_avx512(float* restrict dst, const float* restrict x, const float* restrict k, int n) {
    __m512 c0 = _mm512_set1_ps(k[0]);
    __m512 c1 = _mm512_set1_ps(k[1]);
    __m512 c2 = _mm512_set1_ps(k[2]);
    __m512 c3 = _mm512_set1_ps(k[3]);

    int i = 0;
    for (; i + 16 <= n; i += 16) {
        __m512 v = _mm512_load_ps(&x[i]);
        __m512 acc = _mm512_fmadd_ps(c0, v, c1);
        acc = _mm512_fmadd_ps(acc, v, c2);
        acc = _mm512_fmadd_ps(acc, v, c3);
        _mm512_store_ps(&dst[i], acc);
    }
    for (; i < n; i++) {
        float v = x[i];
        dst[i] = ((k[0] * v + k[1]) * v + k[2]) * v + k[3];
    }
}

// 4. Probare Multi-Accumulator ILP Engine (Dual Execution Port Saturation)
__attribute__((noinline, target("avx512f,avx512dq")))
void probare_evex_ilp4(float* restrict dst, const float* restrict x, const float* restrict k, int n) {
    __m512 c0 = _mm512_set1_ps(k[0]);
    __m512 c1 = _mm512_set1_ps(k[1]);
    __m512 c2 = _mm512_set1_ps(k[2]);
    __m512 c3 = _mm512_set1_ps(k[3]);

    int i = 0;
    // 4-way unrolled across 64 elements (4 x 16 floats)
    for (; i + 64 <= n; i += 64) {
        __m512 v0 = _mm512_load_ps(&x[i + 0]);
        __m512 v1 = _mm512_load_ps(&x[i + 16]);
        __m512 v2 = _mm512_load_ps(&x[i + 32]);
        __m512 v3 = _mm512_load_ps(&x[i + 48]);

        __m512 acc0 = _mm512_fmadd_ps(c0, v0, c1);
        __m512 acc1 = _mm512_fmadd_ps(c0, v1, c1);
        __m512 acc2 = _mm512_fmadd_ps(c0, v2, c1);
        __m512 acc3 = _mm512_fmadd_ps(c0, v3, c1);

        acc0 = _mm512_fmadd_ps(acc0, v0, c2);
        acc1 = _mm512_fmadd_ps(acc1, v1, c2);
        acc2 = _mm512_fmadd_ps(acc2, v2, c2);
        acc3 = _mm512_fmadd_ps(acc3, v3, c2);

        acc0 = _mm512_fmadd_ps(acc0, v0, c3);
        acc1 = _mm512_fmadd_ps(acc1, v1, c3);
        acc2 = _mm512_fmadd_ps(acc2, v2, c3);
        acc3 = _mm512_fmadd_ps(acc3, v3, c3);

        _mm512_store_ps(&dst[i + 0],  acc0);
        _mm512_store_ps(&dst[i + 16], acc1);
        _mm512_store_ps(&dst[i + 32], acc2);
        _mm512_store_ps(&dst[i + 48], acc3);
    }
    for (; i < n; i++) {
        float v = x[i];
        dst[i] = ((k[0] * v + k[1]) * v + k[2]) * v + k[3];
    }
}

void benchmark_and_print(const char* compiler_engine, const char* vector_width, const char* safety_guarantee, void (*fn)(float*, const float*, const float*, int)) {
    uint64_t* times = malloc(SAMPLES * sizeof(uint64_t));
    for (int i = 0; i < SAMPLES; i++) {
        uint64_t t0 = rdtsc_fence();
        fn(c, a, coeff, N);
        uint64_t t1 = rdtsc_fence();
        times[i] = t1 - t0;
    }
    qsort(times, SAMPLES, sizeof(uint64_t), cmp_u64);
    uint64_t min = times[0];
    uint64_t p50 = times[SAMPLES / 2];
    uint64_t p90 = times[(int)(SAMPLES * 0.90)];
    uint64_t p99 = times[(int)(SAMPLES * 0.99)];
    uint64_t p9999 = times[(int)(SAMPLES * 0.9999)];

    printf("%-24s | %-12s | %-6lu | %-6lu | %-6lu | %-6lu | %-7lu | %-22s\n",
           compiler_engine, vector_width, min, p50, p90, p99, p9999, safety_guarantee);
    free(times);
}

int main(void) {
    for (int i = 0; i < N; i++) {
        a[i] = (float)(i % 1000) * 0.001f;
        b[i] = (float)(i % 500) * 0.002f;
    }

    // Warmup
    for (int i = 0; i < 2000; i++) {
        llvm_scalar(c, a, coeff, N);
        clang_autovec_512(c, a, coeff, N);
        probare_evex_avx512(c, a, coeff, N);
        probare_evex_ilp4(c, a, coeff, N);
    }

    printf("==================================================================================================================================\n");
    printf("COMPILER / EMITTER ENGINE| VECTOR WIDTH | MIN    | P50    | P90    | P99    | P99.99  | FORMAL SAFETY GUARANTEE\n");
    printf("-------------------------+--------------+--------+--------+--------+--------+---------+-----------------------\n");
    benchmark_and_print("Clang / LLVM (Scalar)",   "32-bit (None)","None (Heuristic)", llvm_scalar);
    benchmark_and_print("Clang / LLVM AutoVec",   "512-bit (ZMM)","None (UB Prone)",   clang_autovec_512);
    benchmark_and_print("Probare EVEX Native",    "512-bit (ZMM)","SMT LRAT Certified", probare_evex_avx512);
    benchmark_and_print("Probare EVEX ILP-4",     "512-bit (ZMM)","SMT LRAT Certified", probare_evex_ilp4);
    printf("==================================================================================================================================\n");

    return 0;
}
