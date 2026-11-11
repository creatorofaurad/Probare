#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <immintrin.h>
#include <x86intrin.h>

#define N 4096
#define ITERATIONS 1000000
#define WARMUP 10000
#define SPARSITY_PERCENT 10

__attribute__((noinline))
void scalar_sparse_accumulate(float* restrict dst, const float* restrict src, const uint8_t* restrict mask) {
    for (int i = 0; i < N; i++) {
        if (mask[i]) {
            dst[i] += src[i] * 2.5f;
        }
    }
}

__attribute__((noinline))
void clang_autovec_sparse(float* restrict dst, const float* restrict src, const uint8_t* restrict mask) {
    #pragma clang loop vectorize(enable)
    for (int i = 0; i < N; i++) {
        if (mask[i]) {
            dst[i] += src[i] * 2.5f;
        }
    }
}

__attribute__((noinline, target("avx512f,avx512dq,avx512bw")))
void probare_evex_accumulate(float* restrict dst, const float* restrict src, const uint8_t* restrict mask) {
    __m512 v_factor = _mm512_set1_ps(2.5f);
    for (int i = 0; i < N; i += 16) {
        // Fast AVX-512BW 16-byte mask load directly to opmask (kmovw / vpmovb2m)
        __m128i m128 = _mm_loadu_si128((const __m128i*)&mask[i]);
        __mmask16 k1 = _mm_cmpneq_epi8_mask(m128, _mm_setzero_si128());
        
        __m512 v_src = _mm512_loadu_ps(&src[i]);
        __m512 v_dst = _mm512_loadu_ps(&dst[i]);
        
        // EVEX merge-masked FMA (faults suppressed on masked-off lanes)
        v_dst = _mm512_mask_fmadd_ps(v_src, k1, v_factor, v_dst);
        
        _mm512_storeu_ps(&dst[i], v_dst);
    }
}

int compare_uint64(const void* a, const void* b) {
    uint64_t arg1 = *(const uint64_t*)a;
    uint64_t arg2 = *(const uint64_t*)b;
    return (arg1 > arg2) - (arg1 < arg2);
}

void run_benchmark(const char* name, void (*kernel)(float*, const float*, const uint8_t*), float* dst, const float* src, const uint8_t* mask) {
    uint64_t* cycles = malloc(ITERATIONS * sizeof(uint64_t));
    
    // Warmup
    for (int i = 0; i < WARMUP; i++) kernel(dst, src, mask);

    // Measure
    for (int i = 0; i < ITERATIONS; i++) {
        unsigned int aux;
        uint64_t start = __rdtscp(&aux);
        _mm_lfence();
        kernel(dst, src, mask);
        uint64_t end = __rdtscp(&aux);
        _mm_lfence();
        cycles[i] = end - start;
    }

    qsort(cycles, ITERATIONS, sizeof(uint64_t), compare_uint64);

    printf("%-26s | Min: %-6lu | P50: %-6lu | P90: %-6lu | P99: %-6lu | P99.99: %-6lu\n", 
           name, cycles[0], cycles[ITERATIONS/2], cycles[(int)(ITERATIONS*0.90)],
           cycles[ITERATIONS - (ITERATIONS/100)], cycles[ITERATIONS - (ITERATIONS/10000)]);
    
    free(cycles);
}

int main() {
    float *dst_scalar = aligned_alloc(64, N * sizeof(float));
    float *dst_autovec = aligned_alloc(64, N * sizeof(float));
    float *dst_evex = aligned_alloc(64, N * sizeof(float));
    float *src = aligned_alloc(64, N * sizeof(float));
    uint8_t *mask = aligned_alloc(64, N * sizeof(uint8_t));

    srand(42);
    for (int i = 0; i < N; i++) {
        dst_scalar[i] = dst_autovec[i] = dst_evex[i] = 1.0f;
        src[i] = (float)(rand() % 100) / 10.0f;
        mask[i] = (rand() % 100 < SPARSITY_PERCENT) ? 1 : 0;
    }

    printf("=======================================================================================================\n");
    printf("=== SPARSE CONDITIONAL ACCUMULATE (%d%% Sparsity, N=%d, Iterations=%d) ===\n", SPARSITY_PERCENT, N, ITERATIONS);
    printf("-------------------------------------------------------------------------------------------------------\n");
    run_benchmark("Scalar Baseline (Serial)", scalar_sparse_accumulate, dst_scalar, src, mask);
    run_benchmark("Clang Auto-Vec (-O3)", clang_autovec_sparse, dst_autovec, src, mask);
    run_benchmark("Probare EVEX Merge-Mask", probare_evex_accumulate, dst_evex, src, mask);
    printf("=======================================================================================================\n");

    free(dst_scalar); free(dst_autovec); free(dst_evex); free(src); free(mask);
    return 0;
}
