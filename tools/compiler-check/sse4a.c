#include <ammintrin.h>
__m128i extract_field(__m128i input) {
    return _mm_extracti_si64(input, 16, 8);
}
__m128i insert_field(__m128i dst, __m128i src) {
    return _mm_inserti_si64(dst, src, 12, 9);
}
void store_scalar(float *f, double *d, __m128 fv, __m128d dv) {
    _mm_stream_ss(f, fv);
    _mm_stream_sd(d, dv);
}
