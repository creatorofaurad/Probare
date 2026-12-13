// benchmarks/bench_dense.c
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

// Scalar: 4 dependent FMAs per element (polynomial evaluation)
__attribute__((noinline, optimize("no-tree-vectorize")))
void scalar_dense(float* restrict dst, const float* restrict x, const float* restrict coeff, int n) {
    for (int i = 0; i < n; i++) {
        float v = x[i];
        // Horner's method: ((c0 * v + c1) * v + c2) * v + c3
        float acc = coeff[0];
        acc = acc * v + coeff[1];
        acc = acc * v + coeff[2];
        acc = acc * v + coeff[3];
        dst[i] = acc;
    }
}

// Auto-vectorized: same work, let Clang vectorize it
__attribute__((noinline))
void autovec_dense(float* restrict dst, const float* restrict x, const float* restrict coeff, int n) {
    #pragma clang loop vectorize(enable) interleave_count(4)
    for (int i = 0; i < n; i++) {
        float v = x[i];
        float acc = coeff[0];
        acc = acc * v + coeff[1];
        acc = acc * v + coeff[2];
        acc = acc * v + coeff[3];
        dst[i] = acc;
    }
}

// Explicit AVX-512 intrinsics: what Probare's emitter produces
__attribute__((noinline, target("avx512f,avx512dq")))
void evex_dense(float* restrict dst, const float* restrict x, const float* restrict coeff, int n) {
    __m512 c0 = _mm512_set1_ps(coeff[0]);
    __m512 c1 = _mm512_set1_ps(coeff[1]);
    __m512 c2 = _mm512_set1_ps(coeff[2]);
    __m512 c3 = _mm512_set1_ps(coeff[3]);

    int i = 0;
    for (; i + 16 <= n; i += 16) {
        __m512 v = _mm512_load_ps(&x[i]);
        __m512 acc = _mm512_fmadd_ps(c0, v, c1);  // c0*v + c1
        acc = _mm512_fmadd_ps(acc, v, c2);         // acc*v + c2
        acc = _mm512_fmadd_ps(acc, v, c3);         // acc*v + c3
        _mm512_store_ps(&dst[i], acc);
    }
    // Tail
    for (; i < n; i++) {
        float v = x[i];
        float acc = coeff[0];
        acc = acc * v + coeff[1];
        acc = acc * v + coeff[2];
        acc = acc * v + coeff[3];
        dst[i] = acc;
    }
}

// Dense matrix-vector multiply (compute-bound, cache-friendly)
__attribute__((noinline, optimize("no-tree-vectorize")))
void scalar_matvec(float* restrict y, const float* restrict A, const float* restrict x, int rows, int cols) {
    for (int i = 0; i < rows; i++) {
        float sum = 0.0f;
        for (int j = 0; j < cols; j++) {
            sum += A[i * cols + j] * x[j];
        }
        y[i] = sum;
    }
}

__attribute__((noinline))
void autovec_matvec(float* restrict y, const float* restrict A, const float* restrict x, int rows, int cols) {
    for (int i = 0; i < rows; i++) {
        float sum = 0.0f;
        #pragma clang loop vectorize(enable)
        for (int j = 0; j < cols; j++) {
            sum += A[i * cols + j] * x[j];
        }
        y[i] = sum;
    }
}

static inline uint64_t rdtsc_fence(void) {
    unsigned int aux;
    uint64_t t = __rdtscp(&aux);
    _mm_lfence();
    return t;
}

int cmp_u64(const void* a, const void* b) {
    return (*(uint64_t*)a > *(uint64_t*)b) - (*(uint64_t*)a < *(uint64_t*)b);
}

void run_bench(const char* name, void (*fn)(float*, const float*, const float*, int)) {
    float coeff[4] = {2.5f, 1.3f, 0.7f, 3.1f};
    uint64_t* times = malloc(SAMPLES * sizeof(uint64_t));
    for (int i = 0; i < SAMPLES; i++) {
        uint64_t t0 = rdtsc_fence();
        fn(c, a, coeff, N);
        uint64_t t1 = rdtsc_fence();
        times[i] = t1 - t0;
    }
    qsort(times, SAMPLES, sizeof(uint64_t), cmp_u64);
    printf("%-25s | Min: %-8lu| P50: %-8lu| P99: %-8lu| P99.99: %-8lu\n",
           name,
           times[0],
           times[SAMPLES / 2],
           times[(int)(SAMPLES * 0.99)],
           times[(int)(SAMPLES * 0.9999)]);
    free(times);
}

void run_matvec_bench(const char* name, void (*fn)(float*, const float*, const float*, int, int), int rows, int cols) {
    float* A = aligned_alloc(64, rows * cols * sizeof(float));
    float* x = aligned_alloc(64, cols * sizeof(float));
    float* y = aligned_alloc(64, rows * sizeof(float));
    for (int i = 0; i < rows * cols; i++) A[i] = (float)(i % 100) * 0.01f;
    for (int i = 0; i < cols; i++) x[i] = (float)(i % 50) * 0.02f;

    uint64_t* times = malloc(SAMPLES * sizeof(uint64_t));
    for (int i = 0; i < SAMPLES; i++) {
        uint64_t t0 = rdtsc_fence();
        fn(y, A, x, rows, cols);
        uint64_t t1 = rdtsc_fence();
        times[i] = t1 - t0;
    }
    qsort(times, SAMPLES, sizeof(uint64_t), cmp_u64);
    printf("%-25s | Min: %-8lu| P50: %-8lu| P99: %-8lu| P99.99: %-8lu\n",
           name,
           times[0],
           times[SAMPLES / 2],
           times[(int)(SAMPLES * 0.99)],
           times[(int)(SAMPLES * 0.9999)]);
    free(times);
    free(A); free(x); free(y);
}

int main(void) {
    for (int i = 0; i < N; i++) {
        a[i] = (float)(i % 1000) * 0.001f;
        b[i] = (float)(i % 500) * 0.002f;
    }

    printf("=== POLYNOMIAL EVALUATION (4 chained FMAs per element, N=%d) ===\n", N);
    for (int i = 0; i < 1000; i++) { scalar_dense(c, a, b, N); autovec_dense(c, a, b, N); }
    run_bench("Scalar (no-vectorize)", scalar_dense);
    run_bench("Clang AutoVec (-O3)", autovec_dense);

    #ifdef __AVX512F__
    for (int i = 0; i < 1000; i++) { evex_dense(c, a, b, N); }
    run_bench("EVEX Intrinsics (512-bit)", evex_dense);
    #else
    printf("%-25s | [Skipped: Host CPU lacks AVX-512 hardware]\n", "EVEX Intrinsics (512-bit)");
    #endif

    printf("\n=== MATRIX-VECTOR MULTIPLY (inner dot product, 64x64) ===\n");
    for (int i = 0; i < 500; i++) {
        float* tmp = aligned_alloc(64, 64 * sizeof(float));
        float* A = aligned_alloc(64, 64 * 64 * sizeof(float));
        float* x = aligned_alloc(64, 64 * sizeof(float));
        memset(tmp, 0, 64 * sizeof(float));
        memset(A, 0, 64 * 64 * sizeof(float));
        memset(x, 0, 64 * sizeof(float));
        scalar_matvec(tmp, A, x, 64, 64);
        autovec_matvec(tmp, A, x, 64, 64);
        free(tmp); free(A); free(x);
    }
    run_matvec_bench("Scalar MatVec", scalar_matvec, 64, 64);
    run_matvec_bench("AutoVec MatVec", autovec_matvec, 64, 64);

    return 0;
}
