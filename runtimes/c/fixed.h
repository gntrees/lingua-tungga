// Lingua Tungga C runtime (fixed-width integers).
#ifndef LT_FIXED_H
#define LT_FIXED_H

#include "lt_core.h"

#define LT_FIXED_DECL(NAME, T) \
    bool lt_fixed_##NAME##_add(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_sub(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_mul(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_div(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_rem(T a, T b, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_neg(T a, T *out, lt_num_error *err); \
    bool lt_fixed_##NAME##_abs(T a, T *out, lt_num_error *err); \
    T lt_fixed_##NAME##_and(T a, T b); \
    T lt_fixed_##NAME##_or(T a, T b); \
    T lt_fixed_##NAME##_xor(T a, T b); \
    T lt_fixed_##NAME##_not(T a); \
    T lt_fixed_##NAME##_shl(T a, uint64_t count); \
    T lt_fixed_##NAME##_shr(T a, uint64_t count); \
    int lt_fixed_##NAME##_cmp(T a, T b); \
    bool lt_fixed_##NAME##_eq(T a, T b); \
    lt_utf8 lt_fixed_##NAME##_disp(T a);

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


/* --- checked predicate arithmetic -------------------------------------- */
typedef struct { bool ok; uint64_t value; } lt_pred_u;
typedef struct { bool ok; int64_t value; } lt_pred_i;

static inline lt_pred_u lt_pred_u_make(uint64_t value, uint64_t max) {
    return (lt_pred_u){ value <= max, value };
}
static inline lt_pred_u lt_pred_u_add(lt_pred_u a, lt_pred_u b, uint64_t max) {
    if (!a.ok || !b.ok || a.value > max - b.value) return (lt_pred_u){ false, 0 };
    return (lt_pred_u){ true, a.value + b.value };
}
static inline lt_pred_u lt_pred_u_sub(lt_pred_u a, lt_pred_u b) {
    if (!a.ok || !b.ok || a.value < b.value) return (lt_pred_u){ false, 0 };
    return (lt_pred_u){ true, a.value - b.value };
}
static inline lt_pred_u lt_pred_u_mul(lt_pred_u a, lt_pred_u b, uint64_t max) {
    if (!a.ok || !b.ok) return (lt_pred_u){ false, 0 };
    if (a.value != 0 && b.value > max / a.value) return (lt_pred_u){ false, 0 };
    return (lt_pred_u){ true, a.value * b.value };
}
static inline lt_pred_u lt_pred_u_neg(lt_pred_u a) {
    if (!a.ok || a.value != 0) return (lt_pred_u){ false, 0 };
    return (lt_pred_u){ true, 0 };
}
static inline bool lt_pred_u_eq(lt_pred_u a, lt_pred_u b) { return a.ok && b.ok && a.value == b.value; }
static inline bool lt_pred_u_ne(lt_pred_u a, lt_pred_u b) { return a.ok && b.ok && a.value != b.value; }
static inline bool lt_pred_u_lt(lt_pred_u a, lt_pred_u b) { return a.ok && b.ok && a.value < b.value; }
static inline bool lt_pred_u_le(lt_pred_u a, lt_pred_u b) { return a.ok && b.ok && a.value <= b.value; }
static inline bool lt_pred_u_gt(lt_pred_u a, lt_pred_u b) { return a.ok && b.ok && a.value > b.value; }
static inline bool lt_pred_u_ge(lt_pred_u a, lt_pred_u b) { return a.ok && b.ok && a.value >= b.value; }

static inline uint64_t lt_pred_abs64(int64_t value) {
    return value < 0 ? (uint64_t)(-(value + 1)) + 1ULL : (uint64_t)value;
}
static inline lt_pred_i lt_pred_i_make(int64_t value, int64_t min, int64_t max) {
    return (lt_pred_i){ value >= min && value <= max, value };
}
static inline lt_pred_i lt_pred_i_add(lt_pred_i a, lt_pred_i b, int64_t min, int64_t max) {
    if (!a.ok || !b.ok) return (lt_pred_i){ false, 0 };
    int64_t x = a.value, y = b.value;
    if ((y > 0 && x > max - y) || (y < 0 && x < min - y)) return (lt_pred_i){ false, 0 };
    return (lt_pred_i){ true, x + y };
}
static inline lt_pred_i lt_pred_i_sub(lt_pred_i a, lt_pred_i b, int64_t min, int64_t max) {
    if (!a.ok || !b.ok) return (lt_pred_i){ false, 0 };
    int64_t x = a.value, y = b.value;
    if ((y > 0 && x < min + y) || (y < 0 && x > max + y)) return (lt_pred_i){ false, 0 };
    return (lt_pred_i){ true, x - y };
}
static inline lt_pred_i lt_pred_i_mul(lt_pred_i a, lt_pred_i b, int64_t min, int64_t max) {
    if (!a.ok || !b.ok) return (lt_pred_i){ false, 0 };
    int64_t x = a.value, y = b.value;
    if (x == 0 || y == 0) return (lt_pred_i){ true, 0 };
    bool negative = (x < 0) != (y < 0);
    uint64_t ux = lt_pred_abs64(x), uy = lt_pred_abs64(y);
    uint64_t limit = negative ? lt_pred_abs64(min) : (uint64_t)max;
    if (ux > limit / uy) return (lt_pred_i){ false, 0 };
    uint64_t product = ux * uy;
    return (lt_pred_i){ true, negative ? (int64_t)((uint64_t)0 - product) : (int64_t)product };
}
static inline lt_pred_i lt_pred_i_neg(lt_pred_i a, int64_t min) {
    if (!a.ok || a.value == min) return (lt_pred_i){ false, 0 };
    return (lt_pred_i){ true, -a.value };
}
static inline bool lt_pred_i_eq(lt_pred_i a, lt_pred_i b) { return a.ok && b.ok && a.value == b.value; }
static inline bool lt_pred_i_ne(lt_pred_i a, lt_pred_i b) { return a.ok && b.ok && a.value != b.value; }
static inline bool lt_pred_i_lt(lt_pred_i a, lt_pred_i b) { return a.ok && b.ok && a.value < b.value; }
static inline bool lt_pred_i_le(lt_pred_i a, lt_pred_i b) { return a.ok && b.ok && a.value <= b.value; }
static inline bool lt_pred_i_gt(lt_pred_i a, lt_pred_i b) { return a.ok && b.ok && a.value > b.value; }
static inline bool lt_pred_i_ge(lt_pred_i a, lt_pred_i b) { return a.ok && b.ok && a.value >= b.value; }

#endif
