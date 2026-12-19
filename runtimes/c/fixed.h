// Lingua Tungga C runtime (fixed-width integers).
#ifndef LT_FIXED_H
#define LT_FIXED_H

#include "lt_core.h"
#include "lt_decimal.h"

/* Portable multi-limb 128-bit integers (two's-complement bit patterns). */
typedef struct {
    uint64_t lo;
    uint64_t hi;
} lt_i128;

typedef struct {
    uint64_t lo;
    uint64_t hi;
} lt_u128;

#define LT_FIXED_DECL(NAME, T) \
    bool lt_fixed_##NAME##_add(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_sub(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_mul(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_div(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_rem(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_neg(T a, T *out, lt_num_error *err); \
    T lt_fixed_##NAME##_and(T a, T b); \
    T lt_fixed_##NAME##_or(T a, T b); \
    T lt_fixed_##NAME##_xor(T a, T b); \
    T lt_fixed_##NAME##_not(T a); \
    T lt_fixed_##NAME##_shl(T a, uint64_t count); \
    T lt_fixed_##NAME##_shr(T a, uint64_t count); \
    int lt_fixed_##NAME##_cmp(T a, T b); \
    bool lt_fixed_##NAME##_eq(T a, T b); \
    lt_str lt_fixed_##NAME##_disp(T a);

LT_FIXED_DECL(i8, int8_t)
LT_FIXED_DECL(i16, int16_t)
LT_FIXED_DECL(i32, int32_t)
LT_FIXED_DECL(i64, int64_t)
LT_FIXED_DECL(i128, lt_i128)
LT_FIXED_DECL(u8, uint8_t)
LT_FIXED_DECL(u16, uint16_t)
LT_FIXED_DECL(u32, uint32_t)
LT_FIXED_DECL(u64, uint64_t)
LT_FIXED_DECL(u128, lt_u128)

/* Conversion helpers across 128-bit and native widths. */
lt_i128 lt_i128_from_i64(int64_t value);
lt_i128 lt_i128_from_u64(uint64_t value);
lt_u128 lt_u128_from_i64(int64_t value);
lt_u128 lt_u128_from_u64(uint64_t value);
bool lt_i128_fits_signed(lt_i128 value, int bits, int64_t *out);
bool lt_i128_fits_unsigned(lt_i128 value, int bits, uint64_t *out);
bool lt_u128_fits_signed(lt_u128 value, int bits, int64_t *out);
bool lt_u128_fits_unsigned(lt_u128 value, int bits, uint64_t *out);

#endif
