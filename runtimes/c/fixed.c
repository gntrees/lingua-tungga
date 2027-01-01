#include "lt_runtime.h"

#include <stdio.h>
#include <string.h>

/* --- helpers ----------------------------------------------------------- */

static uint64_t lt_fixed_abs64(int64_t value) {
    if (value < 0) {
        return (uint64_t)(-(value + 1)) + 1ULL;
    }
    return (uint64_t)value;
}

static lt_utf8 lt_fixed_copy_text(const char *text) {
    size_t len = strlen(text);
    char *data = (char *)lt_alloc(len + 1);
    memcpy(data, text, len + 1);
    lt_utf8 out = {(const uint8_t *)data, len};
    return out;
}

/* --- native signed widths ---------------------------------------------- */

#define LT_DEFINE_SIGNED(NAME, T, MINV, MAXV, FORMAT) \
    bool lt_fixed_##NAME##_add(T a, T b, T *out, lt_num_error *err) { \
        int64_t x = (int64_t)a, y = (int64_t)b; \
        int64_t lo = (int64_t)(MINV), hi = (int64_t)(MAXV); \
        if ((y > 0 && x > hi - y) || (y < 0 && x < lo - y)) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        if (out) *out = (T)(x + y); \
        return true; \
    } \
    bool lt_fixed_##NAME##_sub(T a, T b, T *out, lt_num_error *err) { \
        int64_t x = (int64_t)a, y = (int64_t)b; \
        int64_t lo = (int64_t)(MINV), hi = (int64_t)(MAXV); \
        if ((y > 0 && x < lo + y) || (y < 0 && x > hi + y)) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        if (out) *out = (T)(x - y); \
        return true; \
    } \
    bool lt_fixed_##NAME##_mul(T a, T b, T *out, lt_num_error *err) { \
        int64_t x = (int64_t)a, y = (int64_t)b; \
        int64_t lo = (int64_t)(MINV), hi = (int64_t)(MAXV); \
        if (x == 0 || y == 0) { \
            if (out) *out = (T)0; \
            return true; \
        } \
        bool negative = (x < 0) != (y < 0); \
        uint64_t ux = lt_fixed_abs64(x), uy = lt_fixed_abs64(y); \
        uint64_t limit = negative ? lt_fixed_abs64(lo) : (uint64_t)hi; \
        if (ux > limit / uy) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        uint64_t product = ux * uy; \
        if (out) *out = (T)(negative ? (uint64_t)0 - product : product); \
        return true; \
    } \
    bool lt_fixed_##NAME##_div(T a, T b, T *out, lt_num_error *err) { \
        int64_t x = (int64_t)a, y = (int64_t)b; \
        int64_t lo = (int64_t)(MINV); \
        if (y == 0) { \
            if (err) *err = LT_NUM_DIVISION_BY_ZERO; \
            return false; \
        } \
        if (x == lo && y == -1) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        if (out) *out = (T)(x / y); \
        return true; \
    } \
    bool lt_fixed_##NAME##_rem(T a, T b, T *out, lt_num_error *err) { \
        int64_t x = (int64_t)a, y = (int64_t)b; \
        int64_t lo = (int64_t)(MINV); \
        if (y == 0) { \
            if (err) *err = LT_NUM_DIVISION_BY_ZERO; \
            return false; \
        } \
        if (x == lo && y == -1) { \
            if (out) *out = (T)0; \
            return true; \
        } \
        if (out) *out = (T)(x % y); \
        return true; \
    } \
    bool lt_fixed_##NAME##_neg(T a, T *out, lt_num_error *err) { \
        int64_t x = (int64_t)a; \
        if (x == (int64_t)(MINV)) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        if (out) *out = (T)(-x); \
        return true; \
    } \
    bool lt_fixed_##NAME##_abs(T a, T *out, lt_num_error *err) { \
        int64_t x = (int64_t)a; \
        if (x == (int64_t)(MINV)) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        if (out) *out = (T)(x < 0 ? -x : x); \
        return true; \
    } \
    T lt_fixed_##NAME##_and(T a, T b) { return (T)((uint64_t)a & (uint64_t)b); } \
    T lt_fixed_##NAME##_or(T a, T b) { return (T)((uint64_t)a | (uint64_t)b); } \
    T lt_fixed_##NAME##_xor(T a, T b) { return (T)((uint64_t)a ^ (uint64_t)b); } \
    T lt_fixed_##NAME##_not(T a) { return (T)(~(uint64_t)a); } \
    T lt_fixed_##NAME##_shl(T a, uint64_t count) { \
        unsigned shift = (unsigned)(count % (uint64_t)(sizeof(T) * 8)); \
        return (T)((uint64_t)a << shift); \
    } \
    T lt_fixed_##NAME##_shr(T a, uint64_t count) { \
        unsigned shift = (unsigned)(count % (uint64_t)(sizeof(T) * 8)); \
        uint64_t raw = (uint64_t)a; \
        if ((int64_t)a < 0) { \
            uint64_t fill = shift == 0 ? 0 : (~(uint64_t)0 << (64 - shift)); \
            return (T)((raw >> shift) | fill); \
        } \
        return (T)(raw >> shift); \
    } \
    int lt_fixed_##NAME##_cmp(T a, T b) { \
        return (a < b) ? -1 : ((a > b) ? 1 : 0); \
    } \
    bool lt_fixed_##NAME##_eq(T a, T b) { return a == b; } \
    lt_utf8 lt_fixed_##NAME##_disp(T a) { \
        char text[64]; \
        snprintf(text, sizeof(text), FORMAT, (long long)a); \
        return lt_fixed_copy_text(text); \
    }

LT_DEFINE_SIGNED(i8, int8_t, INT8_MIN, INT8_MAX, "%lld")
LT_DEFINE_SIGNED(i16, int16_t, INT16_MIN, INT16_MAX, "%lld")
LT_DEFINE_SIGNED(i32, int32_t, INT32_MIN, INT32_MAX, "%lld")
LT_DEFINE_SIGNED(i64, int64_t, INT64_MIN, INT64_MAX, "%lld")

/* --- native unsigned widths --------------------------------------------- */

#define LT_DEFINE_UNSIGNED(NAME, T, MAXV) \
    bool lt_fixed_##NAME##_add(T a, T b, T *out, lt_num_error *err) { \
        uint64_t x = (uint64_t)a, y = (uint64_t)b; \
        uint64_t max = (uint64_t)(MAXV); \
        if (x > max - y) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        if (out) *out = (T)(x + y); \
        return true; \
    } \
    bool lt_fixed_##NAME##_sub(T a, T b, T *out, lt_num_error *err) { \
        uint64_t x = (uint64_t)a, y = (uint64_t)b; \
        if (x < y) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        if (out) *out = (T)(x - y); \
        return true; \
    } \
    bool lt_fixed_##NAME##_mul(T a, T b, T *out, lt_num_error *err) { \
        uint64_t x = (uint64_t)a, y = (uint64_t)b; \
        uint64_t max = (uint64_t)(MAXV); \
        if (x != 0 && y > max / x) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        if (out) *out = (T)(x * y); \
        return true; \
    } \
    bool lt_fixed_##NAME##_div(T a, T b, T *out, lt_num_error *err) { \
        uint64_t x = (uint64_t)a, y = (uint64_t)b; \
        if (y == 0) { \
            if (err) *err = LT_NUM_DIVISION_BY_ZERO; \
            return false; \
        } \
        if (out) *out = (T)(x / y); \
        return true; \
    } \
    bool lt_fixed_##NAME##_rem(T a, T b, T *out, lt_num_error *err) { \
        uint64_t x = (uint64_t)a, y = (uint64_t)b; \
        if (y == 0) { \
            if (err) *err = LT_NUM_DIVISION_BY_ZERO; \
            return false; \
        } \
        if (out) *out = (T)(x % y); \
        return true; \
    } \
    bool lt_fixed_##NAME##_neg(T a, T *out, lt_num_error *err) { \
        if ((uint64_t)a != 0) { \
            if (err) *err = LT_NUM_OVERFLOW; \
            return false; \
        } \
        if (out) *out = (T)0; \
        return true; \
    } \
    bool lt_fixed_##NAME##_abs(T a, T *out, lt_num_error *err) { \
        (void)err; \
        if (out) *out = a; \
        return true; \
    } \
    T lt_fixed_##NAME##_and(T a, T b) { return (T)((uint64_t)a & (uint64_t)b); } \
    T lt_fixed_##NAME##_or(T a, T b) { return (T)((uint64_t)a | (uint64_t)b); } \
    T lt_fixed_##NAME##_xor(T a, T b) { return (T)((uint64_t)a ^ (uint64_t)b); } \
    T lt_fixed_##NAME##_not(T a) { return (T)(~(uint64_t)a); } \
    T lt_fixed_##NAME##_shl(T a, uint64_t count) { \
        unsigned shift = (unsigned)(count % (uint64_t)(sizeof(T) * 8)); \
        return (T)((uint64_t)a << shift); \
    } \
    T lt_fixed_##NAME##_shr(T a, uint64_t count) { \
        unsigned shift = (unsigned)(count % (uint64_t)(sizeof(T) * 8)); \
        return (T)((uint64_t)a >> shift); \
    } \
    int lt_fixed_##NAME##_cmp(T a, T b) { \
        return (a < b) ? -1 : ((a > b) ? 1 : 0); \
    } \
    bool lt_fixed_##NAME##_eq(T a, T b) { return a == b; } \
    lt_utf8 lt_fixed_##NAME##_disp(T a) { \
        char text[64]; \
        snprintf(text, sizeof(text), "%llu", (unsigned long long)a); \
        return lt_fixed_copy_text(text); \
    }

LT_DEFINE_UNSIGNED(u8, uint8_t, UINT8_MAX)
LT_DEFINE_UNSIGNED(u16, uint16_t, UINT16_MAX)
LT_DEFINE_UNSIGNED(u32, uint32_t, UINT32_MAX)
LT_DEFINE_UNSIGNED(u64, uint64_t, UINT64_MAX)

/* --- portable 128-bit arithmetic ---------------------------------------- */

static bool lt_u128_is_zero(lt_u128 value) {
    return value.hi == 0 && value.lo == 0;
}

static int lt_u128_cmp_raw(lt_u128 a, lt_u128 b) {
    if (a.hi < b.hi) return -1;
    if (a.hi > b.hi) return 1;
    if (a.lo < b.lo) return -1;
    if (a.lo > b.lo) return 1;
    return 0;
}

static int lt_i128_cmp_raw(lt_i128 a, lt_i128 b) {
    int64_t ah = (int64_t)a.hi, bh = (int64_t)b.hi;
    if (ah < bh) return -1;
    if (ah > bh) return 1;
    if (a.lo < b.lo) return -1;
    if (a.lo > b.lo) return 1;
    return 0;
}

static lt_u128 lt_u128_negate(lt_u128 value) {
    lt_u128 out;
    out.lo = 0ULL - value.lo;
    out.hi = ~value.hi + (out.lo == 0 ? 1ULL : 0ULL);
    return out;
}

static bool lt_u128_add_raw(lt_u128 a, lt_u128 b, lt_u128 *out) {
    uint64_t lo = a.lo + b.lo;
    uint64_t carry = lo < a.lo;
    uint64_t hi = a.hi + b.hi;
    uint64_t carry2 = hi < a.hi;
    uint64_t hi2 = hi + carry;
    uint64_t carry3 = hi2 < hi;
    out->lo = lo;
    out->hi = hi2;
    return carry2 | carry3;
}

static bool lt_u128_sub_raw(lt_u128 a, lt_u128 b, lt_u128 *out) {
    uint64_t lo = a.lo - b.lo;
    uint64_t borrow = a.lo < b.lo;
    uint64_t hi = a.hi - b.hi;
    uint64_t borrow2 = a.hi < b.hi;
    uint64_t hi2 = hi - borrow;
    uint64_t borrow3 = hi < borrow;
    out->lo = lo;
    out->hi = hi2;
    return borrow2 | borrow3;
}

static bool lt_u128_mul_raw(lt_u128 a, lt_u128 b, lt_u128 *out) {
    uint32_t al[4], bl[4], rl[8];
    al[0] = (uint32_t)a.lo;
    al[1] = (uint32_t)(a.lo >> 32);
    al[2] = (uint32_t)a.hi;
    al[3] = (uint32_t)(a.hi >> 32);
    bl[0] = (uint32_t)b.lo;
    bl[1] = (uint32_t)(b.lo >> 32);
    bl[2] = (uint32_t)b.hi;
    bl[3] = (uint32_t)(b.hi >> 32);
    for (int i = 0; i < 8; i++) rl[i] = 0;
    for (int i = 0; i < 4; i++) {
        uint64_t carry = 0;
        for (int j = 0; j < 4; j++) {
            uint64_t cur = (uint64_t)al[i] * (uint64_t)bl[j] +
                           (uint64_t)rl[i + j] + carry;
            rl[i + j] = (uint32_t)cur;
            carry = cur >> 32;
        }
        int k = i + 4;
        while (carry != 0 && k < 8) {
            uint64_t cur = (uint64_t)rl[k] + carry;
            rl[k] = (uint32_t)cur;
            carry = cur >> 32;
            k++;
        }
    }
    bool overflow = (rl[4] | rl[5] | rl[6] | rl[7]) != 0;
    out->lo = (uint64_t)rl[0] | ((uint64_t)rl[1] << 32);
    out->hi = (uint64_t)rl[2] | ((uint64_t)rl[3] << 32);
    return overflow;
}

static void lt_u128_divmod_raw(lt_u128 num, lt_u128 den, lt_u128 *q_out, lt_u128 *r_out) {
    lt_u128 q = {0, 0};
    uint64_t rem[3] = {0, 0, 0};
    for (int bit = 127; bit >= 0; bit--) {
        uint64_t input = bit >= 64 ? ((num.hi >> (bit - 64)) & 1ULL)
                                   : ((num.lo >> bit) & 1ULL);
        uint64_t high = (rem[2] << 1) | (rem[1] >> 63);
        uint64_t mid = (rem[1] << 1) | (rem[0] >> 63);
        uint64_t low = (rem[0] << 1) | input;
        rem[0] = low;
        rem[1] = mid;
        rem[2] = high;
        if (rem[2] != 0 || rem[1] > den.hi ||
            (rem[1] == den.hi && rem[0] >= den.lo)) {
            uint64_t diff = rem[0] - den.lo;
            uint64_t borrow = rem[0] < den.lo;
            rem[0] = diff;
            uint64_t hi = rem[1] - den.hi;
            uint64_t borrow2 = rem[1] < den.hi;
            uint64_t hi2 = hi - borrow;
            uint64_t borrow3 = hi < borrow;
            rem[1] = hi2;
            rem[2] -= (borrow2 | borrow3);
            if (bit >= 64) {
                q.hi |= 1ULL << (bit - 64);
            } else {
                q.lo |= 1ULL << bit;
            }
        }
    }
    *q_out = q;
    r_out->lo = rem[0];
    r_out->hi = rem[1];
}

static lt_u128 lt_i128_magnitude(lt_i128 value) {
    lt_u128 raw = {value.lo, value.hi};
    if ((int64_t)value.hi < 0) return lt_u128_negate(raw);
    return raw;
}

static lt_i128 lt_i128_from_u128(lt_u128 bits) {
    lt_i128 out = {bits.lo, bits.hi};
    return out;
}

lt_i128 lt_i128_from_i64(int64_t value) {
    lt_i128 out;
    out.lo = (uint64_t)value;
    out.hi = value < 0 ? UINT64_MAX : 0;
    return out;
}

lt_i128 lt_i128_from_u64(uint64_t value) {
    lt_i128 out = {value, 0};
    return out;
}

lt_u128 lt_u128_from_i64(int64_t value) {
    lt_u128 out;
    out.lo = (uint64_t)value;
    out.hi = value < 0 ? UINT64_MAX : 0;
    return out;
}

lt_u128 lt_u128_from_u64(uint64_t value) {
    lt_u128 out = {value, 0};
    return out;
}

static void lt_fixed_set_overflow(lt_num_error *err) {
    if (err) *err = LT_NUM_OVERFLOW;
}

bool lt_fixed_i128_add(lt_i128 a, lt_i128 b, lt_i128 *out, lt_num_error *err) {
    lt_u128 raw = {a.lo, a.hi};
    lt_u128 raw_b = {b.lo, b.hi};
    lt_u128 sum;
    bool carry = lt_u128_add_raw(raw, raw_b, &sum);
    bool same_sign = ((a.hi ^ b.hi) >> 63) == 0;
    bool sum_sign = ((sum.hi ^ a.hi) >> 63) != 0;
    if (same_sign && sum_sign) {
        (void)carry;
        lt_fixed_set_overflow(err);
        return false;
    }
    if (out) *out = lt_i128_from_u128(sum);
    return true;
}

bool lt_fixed_i128_sub(lt_i128 a, lt_i128 b, lt_i128 *out, lt_num_error *err) {
    lt_u128 raw = {a.lo, a.hi};
    lt_u128 raw_b = {b.lo, b.hi};
    lt_u128 diff;
    (void)lt_u128_sub_raw(raw, raw_b, &diff);
    bool diff_signs = ((a.hi ^ b.hi) >> 63) != 0;
    bool out_diff = ((diff.hi ^ a.hi) >> 63) != 0;
    if (diff_signs && out_diff) {
        lt_fixed_set_overflow(err);
        return false;
    }
    if (out) *out = lt_i128_from_u128(diff);
    return true;
}

bool lt_fixed_i128_mul(lt_i128 a, lt_i128 b, lt_i128 *out, lt_num_error *err) {
    if ((a.hi | a.lo | b.hi | b.lo) == 0) {
        if (out) *out = lt_i128_from_i64(0);
        return true;
    }
    bool negative = ((a.hi >> 63) != 0) != ((b.hi >> 63) != 0);
    lt_u128 product;
    if (lt_u128_mul_raw(lt_i128_magnitude(a), lt_i128_magnitude(b), &product)) {
        lt_fixed_set_overflow(err);
        return false;
    }
    if (negative) {
        lt_u128 limit = {0, UINT64_C(0x8000000000000000)};
        if (lt_u128_cmp_raw(product, limit) > 0) {
            lt_fixed_set_overflow(err);
            return false;
        }
        if (out) *out = lt_i128_from_u128(lt_u128_negate(product));
    } else {
        if ((product.hi >> 63) != 0) {
            lt_fixed_set_overflow(err);
            return false;
        }
        if (out) *out = lt_i128_from_u128(product);
    }
    return true;
}

bool lt_fixed_i128_div(lt_i128 a, lt_i128 b, lt_i128 *out, lt_num_error *err) {
    if (b.hi == 0 && b.lo == 0) {
        if (err) *err = LT_NUM_DIVISION_BY_ZERO;
        return false;
    }
    lt_i128 min = {0, UINT64_C(0x8000000000000000)};
    lt_i128 minus_one = {UINT64_MAX, UINT64_MAX};
    if (lt_i128_cmp_raw(a, min) == 0 && lt_i128_cmp_raw(b, minus_one) == 0) {
        lt_fixed_set_overflow(err);
        return false;
    }
    lt_u128 q, r;
    lt_u128_divmod_raw(lt_i128_magnitude(a), lt_i128_magnitude(b), &q, &r);
    bool negative = ((a.hi >> 63) != 0) != ((b.hi >> 63) != 0);
    if (negative) q = lt_u128_negate(q);
    if (out) *out = lt_i128_from_u128(q);
    return true;
}

bool lt_fixed_i128_rem(lt_i128 a, lt_i128 b, lt_i128 *out, lt_num_error *err) {
    if (b.hi == 0 && b.lo == 0) {
        if (err) *err = LT_NUM_DIVISION_BY_ZERO;
        return false;
    }
    lt_i128 min = {0, UINT64_C(0x8000000000000000)};
    lt_i128 minus_one = {UINT64_MAX, UINT64_MAX};
    if (lt_i128_cmp_raw(a, min) == 0 && lt_i128_cmp_raw(b, minus_one) == 0) {
        if (out) *out = lt_i128_from_i64(0);
        return true;
    }
    lt_u128 q, r;
    lt_u128_divmod_raw(lt_i128_magnitude(a), lt_i128_magnitude(b), &q, &r);
    if ((a.hi >> 63) != 0) r = lt_u128_negate(r);
    if (out) *out = lt_i128_from_u128(r);
    return true;
}

bool lt_fixed_i128_neg(lt_i128 a, lt_i128 *out, lt_num_error *err) {
    lt_i128 min = {0, UINT64_C(0x8000000000000000)};
    if (lt_i128_cmp_raw(a, min) == 0) {
        lt_fixed_set_overflow(err);
        return false;
    }
    lt_u128 raw = {a.lo, a.hi};
    if (out) *out = lt_i128_from_u128(lt_u128_negate(raw));
    return true;
}

bool lt_fixed_i128_abs(lt_i128 a, lt_i128 *out, lt_num_error *err) {
    lt_i128 min = {0, UINT64_C(0x8000000000000000)};
    if (lt_i128_cmp_raw(a, min) == 0) {
        lt_fixed_set_overflow(err);
        return false;
    }
    lt_i128 zero = {0, 0};
    if (lt_i128_cmp_raw(a, zero) < 0) {
        lt_u128 raw = {a.lo, a.hi};
        if (out) *out = lt_i128_from_u128(lt_u128_negate(raw));
    } else if (out) {
        *out = a;
    }
    return true;
}

lt_i128 lt_fixed_i128_and(lt_i128 a, lt_i128 b) {
    lt_i128 out = {a.lo & b.lo, a.hi & b.hi};
    return out;
}
lt_i128 lt_fixed_i128_or(lt_i128 a, lt_i128 b) {
    lt_i128 out = {a.lo | b.lo, a.hi | b.hi};
    return out;
}
lt_i128 lt_fixed_i128_xor(lt_i128 a, lt_i128 b) {
    lt_i128 out = {a.lo ^ b.lo, a.hi ^ b.hi};
    return out;
}
lt_i128 lt_fixed_i128_not(lt_i128 a) {
    lt_i128 out = {~a.lo, ~a.hi};
    return out;
}

static lt_u128 lt_u128_shl_raw(lt_u128 a, uint64_t count) {
    unsigned shift = (unsigned)(count % 128ULL);
    lt_u128 out;
    if (shift == 0) return a;
    if (shift < 64) {
        out.hi = (a.hi << shift) | (a.lo >> (64 - shift));
        out.lo = a.lo << shift;
    } else {
        out.hi = a.lo << (shift - 64);
        out.lo = 0;
    }
    return out;
}

static lt_u128 lt_u128_shr_raw(lt_u128 a, uint64_t count) {
    unsigned shift = (unsigned)(count % 128ULL);
    lt_u128 out;
    if (shift == 0) return a;
    if (shift < 64) {
        out.hi = a.hi >> shift;
        out.lo = (a.lo >> shift) | (a.hi << (64 - shift));
    } else {
        out.hi = 0;
        out.lo = a.hi >> (shift - 64);
    }
    return out;
}

lt_i128 lt_fixed_i128_shl(lt_i128 a, uint64_t count) {
    lt_u128 raw = {a.lo, a.hi};
    return lt_i128_from_u128(lt_u128_shl_raw(raw, count));
}

lt_i128 lt_fixed_i128_shr(lt_i128 a, uint64_t count) {
    unsigned shift = (unsigned)(count % 128ULL);
    if (shift == 0) return a;
    lt_u128 raw = {a.lo, a.hi};
    lt_u128 logical = lt_u128_shr_raw(raw, count);
    if ((int64_t)a.hi < 0) {
        if (shift < 64) {
            logical.hi |= ~(uint64_t)0 << (64 - shift);
        } else {
            logical.hi = UINT64_MAX;
            unsigned rem = shift - 64;
            if (rem > 0) {
                logical.lo |= ~(uint64_t)0 << (64 - rem);
            }
        }
    }
    return lt_i128_from_u128(logical);
}

int lt_fixed_i128_cmp(lt_i128 a, lt_i128 b) { return lt_i128_cmp_raw(a, b); }
bool lt_fixed_i128_eq(lt_i128 a, lt_i128 b) { return a.lo == b.lo && a.hi == b.hi; }

static void lt_u128_to_decimal(lt_u128 value, char *out, size_t cap) {
    if (cap == 0) return;
    if (lt_u128_is_zero(value)) {
        out[0] = '0';
        out[1] = '\0';
        return;
    }
    char reversed[48];
    size_t len = 0;
    while (!lt_u128_is_zero(value)) {
        uint64_t rem_hi = 0;
        uint64_t q_hi = value.hi / 10;
        uint64_t rem = value.hi % 10;
        /* divide lo with remainder in rem */
        uint64_t q_lo = 0;
        uint64_t cur = rem;
        for (int bit = 63; bit >= 0; bit--) {
            cur = (cur << 1) | ((value.lo >> bit) & 1ULL);
            if (cur >= 10) {
                cur -= 10;
                q_lo |= 1ULL << bit;
            }
        }
        reversed[len++] = (char)('0' + cur);
        value.hi = q_hi;
        value.lo = q_lo;
        (void)rem_hi;
    }
    size_t pos = 0;
    while (len > 0 && pos + 1 < cap) {
        out[pos++] = reversed[--len];
    }
    out[pos] = '\0';
}

lt_utf8 lt_fixed_i128_disp(lt_i128 value) {
    char text[64];
    if ((int64_t)value.hi < 0) {
        lt_u128 mag = lt_i128_magnitude(value);
        lt_u128_to_decimal(mag, text, sizeof(text));
        char out[66];
        snprintf(out, sizeof(out), "-%s", text);
        return lt_fixed_copy_text(out);
    }
    lt_u128 raw = {value.lo, value.hi};
    lt_u128_to_decimal(raw, text, sizeof(text));
    return lt_fixed_copy_text(text);
}

bool lt_fixed_u128_add(lt_u128 a, lt_u128 b, lt_u128 *out, lt_num_error *err) {
    lt_u128 sum;
    if (lt_u128_add_raw(a, b, &sum)) {
        lt_fixed_set_overflow(err);
        return false;
    }
    if (out) *out = sum;
    return true;
}

bool lt_fixed_u128_sub(lt_u128 a, lt_u128 b, lt_u128 *out, lt_num_error *err) {
    lt_u128 diff;
    if (lt_u128_sub_raw(a, b, &diff)) {
        lt_fixed_set_overflow(err);
        return false;
    }
    if (out) *out = diff;
    return true;
}

bool lt_fixed_u128_mul(lt_u128 a, lt_u128 b, lt_u128 *out, lt_num_error *err) {
    lt_u128 product;
    if (lt_u128_mul_raw(a, b, &product)) {
        lt_fixed_set_overflow(err);
        return false;
    }
    if (out) *out = product;
    return true;
}

bool lt_fixed_u128_div(lt_u128 a, lt_u128 b, lt_u128 *out, lt_num_error *err) {
    if (lt_u128_is_zero(b)) {
        if (err) *err = LT_NUM_DIVISION_BY_ZERO;
        return false;
    }
    lt_u128 q, r;
    lt_u128_divmod_raw(a, b, &q, &r);
    if (out) *out = q;
    return true;
}

bool lt_fixed_u128_rem(lt_u128 a, lt_u128 b, lt_u128 *out, lt_num_error *err) {
    if (lt_u128_is_zero(b)) {
        if (err) *err = LT_NUM_DIVISION_BY_ZERO;
        return false;
    }
    lt_u128 q, r;
    lt_u128_divmod_raw(a, b, &q, &r);
    if (out) *out = r;
    return true;
}

bool lt_fixed_u128_neg(lt_u128 a, lt_u128 *out, lt_num_error *err) {
    if (!lt_u128_is_zero(a)) {
        lt_fixed_set_overflow(err);
        return false;
    }
    if (out) *out = a;
    return true;
}

bool lt_fixed_u128_abs(lt_u128 a, lt_u128 *out, lt_num_error *err) {
    (void)err;
    if (out) *out = a;
    return true;
}

lt_u128 lt_fixed_u128_and(lt_u128 a, lt_u128 b) {
    lt_u128 out = {a.lo & b.lo, a.hi & b.hi};
    return out;
}
lt_u128 lt_fixed_u128_or(lt_u128 a, lt_u128 b) {
    lt_u128 out = {a.lo | b.lo, a.hi | b.hi};
    return out;
}
lt_u128 lt_fixed_u128_xor(lt_u128 a, lt_u128 b) {
    lt_u128 out = {a.lo ^ b.lo, a.hi ^ b.hi};
    return out;
}
lt_u128 lt_fixed_u128_not(lt_u128 a) {
    lt_u128 out = {~a.lo, ~a.hi};
    return out;
}
lt_u128 lt_fixed_u128_shl(lt_u128 a, uint64_t count) {
    return lt_u128_shl_raw(a, count);
}
lt_u128 lt_fixed_u128_shr(lt_u128 a, uint64_t count) {
    return lt_u128_shr_raw(a, count);
}
int lt_fixed_u128_cmp(lt_u128 a, lt_u128 b) { return lt_u128_cmp_raw(a, b); }
bool lt_fixed_u128_eq(lt_u128 a, lt_u128 b) { return a.lo == b.lo && a.hi == b.hi; }

lt_utf8 lt_fixed_u128_disp(lt_u128 value) {
    char text[64];
    lt_u128_to_decimal(value, text, sizeof(text));
    return lt_fixed_copy_text(text);
}

/* --- cross-width checked conversions ------------------------------------ */

static bool lt_fixed_signed_bounds(int bits, int64_t *lo, int64_t *hi) {
    if (bits == 64) {
        *lo = INT64_MIN;
        *hi = INT64_MAX;
        return true;
    }
    if (bits < 8 || bits > 64) return false;
    int64_t half = (int64_t)1 << (bits - 1);
    *lo = -half;
    *hi = half - 1;
    return true;
}

static uint64_t lt_fixed_unsigned_max(int bits) {
    if (bits == 64) return UINT64_MAX;
    if (bits < 1 || bits > 64) return 0;
    return ((uint64_t)1 << bits) - 1ULL;
}

bool lt_i128_fits_signed(lt_i128 value, int bits, int64_t *out) {
    int64_t lo, hi;
    if (!lt_fixed_signed_bounds(bits, &lo, &hi)) return false;
    if (lt_i128_cmp_raw(value, lt_i128_from_i64(lo)) < 0 ||
        lt_i128_cmp_raw(value, lt_i128_from_i64(hi)) > 0) {
        return false;
    }
    if (out) *out = (int64_t)value.lo;
    return true;
}

bool lt_i128_fits_unsigned(lt_i128 value, int bits, uint64_t *out) {
    if ((int64_t)value.hi < 0) return false;
    uint64_t max = lt_fixed_unsigned_max(bits);
    lt_u128 raw = {value.lo, value.hi};
    lt_u128 limit = {max, 0};
    if (lt_u128_cmp_raw(raw, limit) > 0) return false;
    if (out) *out = value.lo;
    return true;
}

bool lt_u128_fits_signed(lt_u128 value, int bits, int64_t *out) {
    int64_t lo, hi;
    if (!lt_fixed_signed_bounds(bits, &lo, &hi)) return false;
    lt_u128 limit = lt_u128_from_i64(hi);
    if (lt_u128_cmp_raw(value, limit) > 0) return false;
    if (out) *out = (int64_t)value.lo;
    return true;
}

bool lt_u128_fits_unsigned(lt_u128 value, int bits, uint64_t *out) {
    uint64_t max = lt_fixed_unsigned_max(bits);
    lt_u128 limit = {max, 0};
    if (lt_u128_cmp_raw(value, limit) > 0) return false;
    if (out) *out = value.lo;
    return true;
}
