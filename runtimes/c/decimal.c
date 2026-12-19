#include "lt_runtime.h"

#include <string.h>

#define LT_DECIMAL_MAX_SCALE 28u

/* --- portable 128/256-bit unsigned limbs --------------------------------- */

typedef struct {
    uint64_t w[4];
} lt_u256;

typedef struct {
    lt_u256 mag;
    bool neg;
} lt_s256;

static lt_u256 u256_zero(void) {
    lt_u256 value = {{0, 0, 0, 0}};
    return value;
}

static lt_u256 u256_from_u64(uint64_t v) {
    lt_u256 value = {{v, 0, 0, 0}};
    return value;
}

static lt_u256 u256_from_words(uint64_t lo, uint64_t hi) {
    lt_u256 value = {{lo, hi, 0, 0}};
    return value;
}

static bool u256_is_zero(lt_u256 a) {
    return (a.w[0] | a.w[1] | a.w[2] | a.w[3]) == 0;
}

static int u256_cmp(lt_u256 a, lt_u256 b) {
    for (int i = 3; i >= 0; i--) {
        if (a.w[i] < b.w[i]) return -1;
        if (a.w[i] > b.w[i]) return 1;
    }
    return 0;
}

static bool u256_add_checked(lt_u256 a, lt_u256 b, lt_u256 *out) {
    uint64_t carry = 0;
    for (int i = 0; i < 4; i++) {
        uint64_t sum = a.w[i] + b.w[i];
        uint64_t carry1 = sum < a.w[i];
        uint64_t total = sum + carry;
        uint64_t carry2 = total < sum;
        out->w[i] = total;
        carry = carry1 | carry2;
    }
    return carry == 0;
}

static void u256_sub(lt_u256 a, lt_u256 b, lt_u256 *out) {
    uint64_t borrow = 0;
    for (int i = 0; i < 4; i++) {
        uint64_t diff = a.w[i] - b.w[i];
        uint64_t borrow1 = a.w[i] < b.w[i];
        uint64_t total = diff - borrow;
        uint64_t borrow2 = diff < borrow;
        out->w[i] = total;
        borrow = borrow1 | borrow2;
    }
}

static void mul64(uint64_t a, uint64_t b, uint64_t *hi, uint64_t *lo) {
    uint64_t a0 = a & 0xffffffffULL;
    uint64_t a1 = a >> 32;
    uint64_t b0 = b & 0xffffffffULL;
    uint64_t b1 = b >> 32;
    uint64_t p00 = a0 * b0;
    uint64_t p11 = a1 * b1;
    uint64_t p01 = a0 * b1;
    uint64_t p10 = a1 * b0;
    uint64_t mid = (p00 >> 32) + (p01 & 0xffffffffULL) +
                   (p10 & 0xffffffffULL);
    *lo = (mid << 32) | (p00 & 0xffffffffULL);
    *hi = p11 + (p01 >> 32) + (p10 >> 32) + (mid >> 32);
}

static bool u256_mul_small(lt_u256 a, uint32_t m, lt_u256 *out) {
    uint64_t carry = 0;
    for (int i = 0; i < 4; i++) {
        uint64_t hi, lo;
        mul64(a.w[i], (uint64_t)m, &hi, &lo);
        uint64_t sum = lo + carry;
        uint64_t carry_out = sum < lo;
        out->w[i] = sum;
        carry = hi + carry_out;
    }
    return carry == 0;
}

static bool u256_mul(lt_u256 a, lt_u256 b, lt_u256 *out) {
    uint32_t al[8], bl[8], rl[16];
    for (int i = 0; i < 4; i++) {
        al[2 * i] = (uint32_t)(a.w[i] & 0xffffffffULL);
        al[2 * i + 1] = (uint32_t)(a.w[i] >> 32);
        bl[2 * i] = (uint32_t)(b.w[i] & 0xffffffffULL);
        bl[2 * i + 1] = (uint32_t)(b.w[i] >> 32);
    }
    for (int i = 0; i < 16; i++) rl[i] = 0;
    for (int i = 0; i < 8; i++) {
        uint64_t carry = 0;
        for (int j = 0; j < 8; j++) {
            uint64_t cur = (uint64_t)al[i] * (uint64_t)bl[j] +
                           (uint64_t)rl[i + j] + carry;
            rl[i + j] = (uint32_t)cur;
            carry = cur >> 32;
        }
        rl[i + 8] = (uint32_t)carry;
    }
    for (int i = 8; i < 16; i++) {
        if (rl[i] != 0) return false;
    }
    for (int i = 0; i < 4; i++) {
        out->w[i] = (uint64_t)rl[2 * i] | ((uint64_t)rl[2 * i + 1] << 32);
    }
    return true;
}

static void u256_shr1(lt_u256 *value) {
    uint64_t carry = 0;
    for (int i = 3; i >= 0; i--) {
        uint64_t next = value->w[i] & 1ULL;
        value->w[i] = (value->w[i] >> 1) | (carry << 63);
        carry = next;
    }
}

static uint32_t u256_div_small(lt_u256 *value, uint32_t divisor) {
    uint64_t rem = 0;
    for (int i = 7; i >= 0; i--) {
        int word = i / 2;
        uint64_t limb = (i % 2 == 0)
                            ? (value->w[word] & 0xffffffffULL)
                            : (value->w[word] >> 32);
        uint64_t cur = rem * 4294967296ULL + limb;
        uint32_t q = (uint32_t)(cur / divisor);
        rem = cur % divisor;
        if (i % 2 == 0) {
            value->w[word] = (value->w[word] & 0xffffffff00000000ULL) |
                             (uint64_t)q;
        } else {
            value->w[word] = (value->w[word] & 0x00000000ffffffffULL) |
                             ((uint64_t)q << 32);
        }
    }
    return (uint32_t)rem;
}

static void u256_divmod(lt_u256 num, lt_u256 den, lt_u256 *q, lt_u256 *r) {
    uint64_t rem[5] = {0, 0, 0, 0, 0};
    lt_u256 quotient = u256_zero();
    for (int bit = 255; bit >= 0; bit--) {
        uint64_t carry = (num.w[bit / 64] >> (bit % 64)) & 1ULL;
        for (int i = 0; i < 5; i++) {
            uint64_t next = rem[i] >> 63;
            rem[i] = (rem[i] << 1) | carry;
            carry = next;
        }
        int cmp = 0;
        if (rem[4] != 0) {
            cmp = 1;
        } else {
            for (int i = 3; i >= 0; i--) {
                if (rem[i] < den.w[i]) {
                    cmp = -1;
                    break;
                }
                if (rem[i] > den.w[i]) {
                    cmp = 1;
                    break;
                }
            }
        }
        if (cmp >= 0) {
            uint64_t borrow = 0;
            for (int i = 0; i < 4; i++) {
                uint64_t diff = rem[i] - den.w[i];
                uint64_t borrow1 = rem[i] < den.w[i];
                uint64_t total = diff - borrow;
                uint64_t borrow2 = diff < borrow;
                rem[i] = total;
                borrow = borrow1 | borrow2;
            }
            rem[4] -= borrow;
            quotient.w[bit / 64] |= 1ULL << (bit % 64);
        }
    }
    *q = quotient;
    *r = u256_from_words(rem[0], rem[1]);
    r->w[2] = rem[2];
    r->w[3] = rem[3];
}

static bool u256_pow10(unsigned exp, lt_u256 *out) {
    lt_u256 value = u256_from_u64(1);
    for (unsigned i = 0; i < exp; i++) {
        if (!u256_mul_small(value, 10, &value)) return false;
    }
    *out = value;
    return true;
}

static lt_u256 u256_gcd(lt_u256 a, lt_u256 b) {
    while (!u256_is_zero(b)) {
        lt_u256 q, r;
        u256_divmod(a, b, &q, &r);
        a = b;
        b = r;
    }
    return a;
}

static lt_u256 u256_i128_max(void) {
    return u256_from_words(UINT64_MAX, 0x7fffffffffffffffULL);
}

static lt_u256 u256_i128_min_mag(void) {
    return u256_from_words(0, 0x8000000000000000ULL);
}

static lt_s256 s256_from_decimal(lt_decimal d) {
    lt_s256 value;
    uint64_t lo = d.lo;
    uint64_t hi = (uint64_t)d.hi;
    if (d.hi < 0) {
        uint64_t nlo = ~lo + 1ULL;
        uint64_t nhi = ~hi + (nlo == 0 ? 1ULL : 0ULL);
        value.mag = u256_from_words(nlo, nhi);
        value.neg = true;
    } else {
        value.mag = u256_from_words(lo, hi);
        value.neg = false;
    }
    return value;
}

static lt_decimal dec_from_s256(lt_s256 value, uint8_t scale) {
    lt_decimal d;
    d.scale = scale;
    if (u256_is_zero(value.mag) || !value.neg) {
        d.lo = value.mag.w[0];
        d.hi = (int64_t)value.mag.w[1];
    } else {
        uint64_t lo = ~value.mag.w[0] + 1ULL;
        uint64_t hi = ~value.mag.w[1] + (lo == 0 ? 1ULL : 0ULL);
        d.lo = lo;
        d.hi = (int64_t)hi;
    }
    return d;
}

static bool mag_fits_i128(lt_u256 mag, bool neg) {
    if (mag.w[2] != 0 || mag.w[3] != 0) return false;
    if (neg) {
        if (mag.w[1] > 0x8000000000000000ULL) return false;
        if (mag.w[1] == 0x8000000000000000ULL && mag.w[0] != 0) return false;
        return true;
    }
    return mag.w[1] <= 0x7fffffffffffffffULL;
}

static bool s256_scale10(lt_s256 value, unsigned exp, lt_s256 *out) {
    lt_u256 factor;
    if (!u256_pow10(exp, &factor)) return false;
    lt_u256 mag;
    if (!u256_mul(value.mag, factor, &mag)) return false;
    out->mag = mag;
    out->neg = value.neg && !u256_is_zero(mag);
    return true;
}

static bool s256_add(lt_s256 a, lt_s256 b, lt_s256 *out) {
    if (a.neg == b.neg) {
        lt_u256 mag;
        if (!u256_add_checked(a.mag, b.mag, &mag)) return false;
        out->mag = mag;
        out->neg = !u256_is_zero(mag) && a.neg;
        return true;
    }
    int cmp = u256_cmp(a.mag, b.mag);
    if (cmp == 0) {
        out->mag = u256_zero();
        out->neg = false;
    } else if (cmp > 0) {
        lt_u256 mag;
        u256_sub(a.mag, b.mag, &mag);
        out->mag = mag;
        out->neg = a.neg;
    } else {
        lt_u256 mag;
        u256_sub(b.mag, a.mag, &mag);
        out->mag = mag;
        out->neg = b.neg;
    }
    return true;
}

static bool s256_sub(lt_s256 a, lt_s256 b, lt_s256 *out) {
    b.neg = !b.neg && !u256_is_zero(b.mag);
    return s256_add(a, b, out);
}

static int s256_cmp(lt_s256 a, lt_s256 b) {
    bool az = u256_is_zero(a.mag);
    bool bz = u256_is_zero(b.mag);
    if (az && bz) return 0;
    if (az) return b.neg ? 1 : -1;
    if (bz) return a.neg ? -1 : 1;
    if (a.neg != b.neg) return a.neg ? -1 : 1;
    int cmp = u256_cmp(a.mag, b.mag);
    return a.neg ? -cmp : cmp;
}

/* --- helpers -------------------------------------------------------------- */

static bool decimal_fail(lt_num_error *err, lt_num_error code) {
    if (err != NULL) *err = code;
    return false;
}

static bool rounding_valid(lt_rounding mode) {
    switch (mode) {
        case LT_ROUND_HALF_EVEN:
        case LT_ROUND_HALF_UP:
        case LT_ROUND_TRUNC:
        case LT_ROUND_FLOOR:
        case LT_ROUND_CEIL:
            return true;
        default:
            return false;
    }
}

static bool round_args_valid(int64_t scale, lt_rounding mode) {
    if (scale < 0 || scale > (int64_t)LT_DECIMAL_MAX_SCALE) return false;
    return rounding_valid(mode);
}

/* Rounds signed num/den (den > 0) to an integer in lt_s256. */
static bool round_ratio(lt_s256 num, lt_u256 den, lt_rounding mode,
                        lt_s256 *out) {
    lt_u256 q, r;
    u256_divmod(num.mag, den, &q, &r);
    bool increment = false;
    if (!u256_is_zero(r)) {
        switch (mode) {
            case LT_ROUND_TRUNC:
                increment = false;
                break;
            case LT_ROUND_FLOOR:
                increment = num.neg;
                break;
            case LT_ROUND_CEIL:
                increment = !num.neg;
                break;
            case LT_ROUND_HALF_UP: {
                lt_u256 twice;
                if (!u256_add_checked(r, r, &twice)) return false;
                increment = u256_cmp(twice, den) >= 0;
                break;
            }
            case LT_ROUND_HALF_EVEN: {
                lt_u256 twice;
                if (!u256_add_checked(r, r, &twice)) return false;
                int cmp = u256_cmp(twice, den);
                if (cmp > 0) {
                    increment = true;
                } else if (cmp == 0) {
                    increment = (q.w[0] & 1ULL) != 0;
                }
                break;
            }
            default:
                return false;
        }
    }
    if (increment) {
        lt_u256 one = u256_from_u64(1);
        if (!u256_add_checked(q, one, &q)) return false;
    }
    out->mag = q;
    out->neg = num.neg && !u256_is_zero(q);
    return true;
}

static bool finish_round(lt_s256 value, uint8_t scale, lt_decimal *out,
                         lt_num_error *err) {
    if (!mag_fits_i128(value.mag, value.neg)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    if (out != NULL) *out = dec_from_s256(value, scale);
    return true;
}

/* Exact value * 10^diff; checks the i128 coefficient range before scaling. */
static bool finish_scaled_exact(lt_s256 value, unsigned diff, uint8_t scale,
                                lt_decimal *out, lt_num_error *err) {
    if (u256_is_zero(value.mag)) {
        if (out != NULL) *out = dec_from_s256(value, scale);
        return true;
    }
    lt_u256 mult;
    if (!u256_pow10(diff, &mult)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_u256 limit = value.neg ? u256_i128_min_mag() : u256_i128_max();
    lt_u256 max_mag, rem;
    u256_divmod(limit, mult, &max_mag, &rem);
    if (u256_cmp(value.mag, max_mag) > 0) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_u256 product;
    if (!u256_mul(value.mag, mult, &product)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    value.mag = product;
    value.neg = value.neg && !u256_is_zero(product);
    if (out != NULL) *out = dec_from_s256(value, scale);
    return true;
}

/* --- public validation / display ----------------------------------------- */

bool lt_decimal_valid(lt_decimal d) {
    return d.scale <= LT_DECIMAL_MAX_SCALE;
}

const char *lt_num_error_display(lt_num_error error) {
    switch (error) {
        case LT_NUM_DIVISION_BY_ZERO:
            return "NumError.DivisionByZero";
        case LT_NUM_OVERFLOW:
            return "NumError.Overflow";
        case LT_NUM_SCALE_OVERFLOW:
            return "NumError.ScaleOverflow";
        case LT_NUM_NON_TERMINATING:
            return "NumError.NonTerminating";
        default:
            return "NumError.Unknown";
    }
}

const char *lt_rounding_display(lt_rounding mode) {
    switch (mode) {
        case LT_ROUND_HALF_EVEN:
            return "Rounding.HalfEven";
        case LT_ROUND_HALF_UP:
            return "Rounding.HalfUp";
        case LT_ROUND_TRUNC:
            return "Rounding.Trunc";
        case LT_ROUND_FLOOR:
            return "Rounding.Floor";
        case LT_ROUND_CEIL:
            return "Rounding.Ceil";
        default:
            return "Rounding.Unknown";
    }
}

/* --- conversion / inspection --------------------------------------------- */

lt_decimal lt_decimal_from_i64(int64_t value) {
    lt_decimal d;
    d.scale = 0;
    if (value >= 0) {
        d.lo = (uint64_t)value;
        d.hi = 0;
    } else {
        d.lo = (uint64_t)value;
        d.hi = -1;
    }
    return d;
}

bool lt_decimal_to_i64(lt_decimal d, int64_t *out) {
    if (!lt_decimal_valid(d)) return false;
    lt_s256 value = s256_from_decimal(d);
    lt_u256 quotient = value.mag;
    if (d.scale != 0) {
        lt_u256 divisor;
        if (!u256_pow10(d.scale, &divisor)) return false;
        lt_u256 rem;
        u256_divmod(value.mag, divisor, &quotient, &rem);
        if (!u256_is_zero(rem)) return false;
    }
    if (quotient.w[1] != 0 || quotient.w[2] != 0 || quotient.w[3] != 0) {
        return false;
    }
    uint64_t mag = quotient.w[0];
    if (value.neg) {
        if (mag > 0x8000000000000000ULL) return false;
        if (mag == 0x8000000000000000ULL) {
            if (out != NULL) *out = INT64_MIN;
            return true;
        }
        if (out != NULL) *out = -(int64_t)mag;
    } else {
        if (mag > 0x7fffffffffffffffULL) return false;
        if (out != NULL) *out = (int64_t)mag;
    }
    return true;
}

int64_t lt_decimal_scale(lt_decimal d) {
    return (int64_t)d.scale;
}

/* --- exact arithmetic ---------------------------------------------------- */

static bool add_or_sub(lt_decimal a, lt_decimal b, bool subtract,
                       lt_decimal *out, lt_num_error *err) {
    if (!lt_decimal_valid(a) || !lt_decimal_valid(b)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    unsigned common = a.scale > b.scale ? a.scale : b.scale;
    lt_s256 left = s256_from_decimal(a);
    lt_s256 right = s256_from_decimal(b);
    if (!s256_scale10(left, common - a.scale, &left) ||
        !s256_scale10(right, common - b.scale, &right)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_s256 result;
    bool ok = subtract ? s256_sub(left, right, &result)
                       : s256_add(left, right, &result);
    if (!ok) return decimal_fail(err, LT_NUM_OVERFLOW);
    if (!mag_fits_i128(result.mag, result.neg)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    if (out != NULL) *out = dec_from_s256(result, (uint8_t)common);
    return true;
}

bool lt_decimal_add(lt_decimal a, lt_decimal b, lt_decimal *out,
                    lt_num_error *err) {
    return add_or_sub(a, b, false, out, err);
}

bool lt_decimal_sub(lt_decimal a, lt_decimal b, lt_decimal *out,
                    lt_num_error *err) {
    return add_or_sub(a, b, true, out, err);
}

bool lt_decimal_mul(lt_decimal a, lt_decimal b, lt_decimal *out,
                    lt_num_error *err) {
    if (!lt_decimal_valid(a) || !lt_decimal_valid(b)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    unsigned scale = (unsigned)a.scale + (unsigned)b.scale;
    if (scale > LT_DECIMAL_MAX_SCALE) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    lt_s256 left = s256_from_decimal(a);
    lt_s256 right = s256_from_decimal(b);
    lt_u256 product;
    if (!u256_mul(left.mag, right.mag, &product)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_s256 result;
    result.mag = product;
    result.neg = (left.neg != right.neg) && !u256_is_zero(product);
    if (!mag_fits_i128(result.mag, result.neg)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    if (out != NULL) *out = dec_from_s256(result, (uint8_t)scale);
    return true;
}

bool lt_decimal_div(lt_decimal a, lt_decimal b, lt_decimal *out,
                    lt_num_error *err) {
    if (!lt_decimal_valid(a) || !lt_decimal_valid(b)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    lt_s256 left = s256_from_decimal(a);
    lt_s256 right = s256_from_decimal(b);
    if (u256_is_zero(right.mag)) {
        return decimal_fail(err, LT_NUM_DIVISION_BY_ZERO);
    }
    unsigned base_scale = a.scale > b.scale ? a.scale : b.scale;
    if (u256_is_zero(left.mag)) {
        lt_s256 zero;
        zero.mag = u256_zero();
        zero.neg = false;
        if (out != NULL) *out = dec_from_s256(zero, (uint8_t)base_scale);
        return true;
    }

    lt_s256 numerator = left;
    lt_s256 denominator = right;
    if (b.scale >= a.scale) {
        if (!s256_scale10(numerator, (unsigned)(b.scale - a.scale),
                          &numerator)) {
            return decimal_fail(err, LT_NUM_OVERFLOW);
        }
    } else {
        if (!s256_scale10(denominator, (unsigned)(a.scale - b.scale),
                          &denominator)) {
            return decimal_fail(err, LT_NUM_OVERFLOW);
        }
    }
    bool negative = numerator.neg != denominator.neg;
    lt_u256 n = numerator.mag;
    lt_u256 d = denominator.mag;

    lt_u256 gcd = u256_gcd(n, d);
    lt_u256 qn, qd, rn, rd;
    u256_divmod(n, gcd, &qn, &rn);
    u256_divmod(d, gcd, &qd, &rd);
    n = qn;
    d = qd;

    int twos = 0;
    while ((d.w[0] & 1ULL) == 0) {
        u256_shr1(&d);
        twos++;
    }
    int fives = 0;
    for (;;) {
        lt_u256 trial = d;
        uint32_t rem = u256_div_small(&trial, 5);
        if (rem != 0) break;
        d = trial;
        fives++;
    }
    if (!(d.w[0] == 1 && d.w[1] == 0 && d.w[2] == 0 && d.w[3] == 0)) {
        return decimal_fail(err, LT_NUM_NON_TERMINATING);
    }

    int required = twos > fives ? twos : fives;
    int scale = (int)base_scale > required ? (int)base_scale : required;
    if (scale > (int)LT_DECIMAL_MAX_SCALE) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }

    lt_u256 multiplier = u256_from_u64(1);
    for (int i = twos; i < scale; i++) {
        if (!u256_mul_small(multiplier, 2, &multiplier)) {
            return decimal_fail(err, LT_NUM_OVERFLOW);
        }
    }
    for (int i = fives; i < scale; i++) {
        if (!u256_mul_small(multiplier, 5, &multiplier)) {
            return decimal_fail(err, LT_NUM_OVERFLOW);
        }
    }

    lt_u256 limit = negative ? u256_i128_min_mag() : u256_i128_max();
    lt_u256 max_n, rem_limit;
    u256_divmod(limit, multiplier, &max_n, &rem_limit);
    if (u256_cmp(n, max_n) > 0) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_u256 coefficient;
    if (!u256_mul(n, multiplier, &coefficient)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_s256 result;
    result.mag = coefficient;
    result.neg = negative && !u256_is_zero(coefficient);
    if (!mag_fits_i128(result.mag, result.neg)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    if (out != NULL) *out = dec_from_s256(result, (uint8_t)scale);
    return true;
}

bool lt_decimal_rem(lt_decimal a, lt_decimal b, lt_decimal *out,
                    lt_num_error *err) {
    if (!lt_decimal_valid(a) || !lt_decimal_valid(b)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    lt_s256 left = s256_from_decimal(a);
    lt_s256 right = s256_from_decimal(b);
    if (u256_is_zero(right.mag)) {
        return decimal_fail(err, LT_NUM_DIVISION_BY_ZERO);
    }
    unsigned common = a.scale > b.scale ? a.scale : b.scale;
    if (!s256_scale10(left, common - a.scale, &left) ||
        !s256_scale10(right, common - b.scale, &right)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    if (!mag_fits_i128(left.mag, left.neg) ||
        !mag_fits_i128(right.mag, right.neg)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_u256 quotient, remainder;
    u256_divmod(left.mag, right.mag, &quotient, &remainder);
    lt_s256 result;
    result.mag = remainder;
    result.neg = left.neg && !u256_is_zero(remainder);
    if (out != NULL) *out = dec_from_s256(result, (uint8_t)common);
    return true;
}

bool lt_decimal_neg(lt_decimal d, lt_decimal *out, lt_num_error *err) {
    if (!lt_decimal_valid(d)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    lt_s256 value = s256_from_decimal(d);
    lt_s256 result;
    result.mag = value.mag;
    result.neg = !value.neg && !u256_is_zero(value.mag);
    if (!mag_fits_i128(result.mag, result.neg)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    if (out != NULL) *out = dec_from_s256(result, d.scale);
    return true;
}

bool lt_decimal_abs(lt_decimal d, lt_decimal *out, lt_num_error *err) {
    if (!lt_decimal_valid(d)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    lt_s256 value = s256_from_decimal(d);
    lt_s256 result;
    result.mag = value.mag;
    result.neg = false;
    if (!mag_fits_i128(result.mag, false)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    if (out != NULL) *out = dec_from_s256(result, d.scale);
    return true;
}

/* --- explicit rounding ---------------------------------------------------- */

bool lt_decimal_round(lt_decimal d, int64_t scale, lt_rounding mode,
                      lt_decimal *out, lt_num_error *err) {
    if (!lt_decimal_valid(d) || !round_args_valid(scale, mode)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    if ((int64_t)d.scale == scale) {
        if (out != NULL) *out = d;
        return true;
    }
    lt_s256 value = s256_from_decimal(d);
    uint8_t target = (uint8_t)scale;
    if (scale > (int64_t)d.scale) {
        unsigned diff = (unsigned)(scale - (int64_t)d.scale);
        return finish_scaled_exact(value, diff, target, out, err);
    }
    unsigned diff = (unsigned)((int64_t)d.scale - scale);
    lt_u256 den;
    if (!u256_pow10(diff, &den)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_s256 rounded;
    if (!round_ratio(value, den, mode, &rounded)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    return finish_round(rounded, target, out, err);
}

static bool add_sub_round(lt_decimal a, lt_decimal b, bool subtract,
                          int64_t scale, lt_rounding mode, lt_decimal *out,
                          lt_num_error *err) {
    if (!lt_decimal_valid(a) || !lt_decimal_valid(b) ||
        !round_args_valid(scale, mode)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    unsigned common = a.scale > b.scale ? a.scale : b.scale;
    lt_s256 left = s256_from_decimal(a);
    lt_s256 right = s256_from_decimal(b);
    if (!s256_scale10(left, common - a.scale, &left) ||
        !s256_scale10(right, common - b.scale, &right)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_s256 num;
    bool ok = subtract ? s256_sub(left, right, &num)
                       : s256_add(left, right, &num);
    if (!ok) return decimal_fail(err, LT_NUM_OVERFLOW);
    uint8_t target = (uint8_t)scale;
    if ((unsigned)scale >= common) {
        unsigned diff = (unsigned)scale - common;
        return finish_scaled_exact(num, diff, target, out, err);
    }
    unsigned diff = common - (unsigned)scale;
    lt_u256 den;
    if (!u256_pow10(diff, &den)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_s256 rounded;
    if (!round_ratio(num, den, mode, &rounded)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    return finish_round(rounded, target, out, err);
}

bool lt_decimal_add_round(lt_decimal a, lt_decimal b, int64_t scale,
                          lt_rounding mode, lt_decimal *out,
                          lt_num_error *err) {
    return add_sub_round(a, b, false, scale, mode, out, err);
}

bool lt_decimal_sub_round(lt_decimal a, lt_decimal b, int64_t scale,
                          lt_rounding mode, lt_decimal *out,
                          lt_num_error *err) {
    return add_sub_round(a, b, true, scale, mode, out, err);
}

bool lt_decimal_mul_round(lt_decimal a, lt_decimal b, int64_t scale,
                          lt_rounding mode, lt_decimal *out,
                          lt_num_error *err) {
    if (!lt_decimal_valid(a) || !lt_decimal_valid(b) ||
        !round_args_valid(scale, mode)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    lt_s256 left = s256_from_decimal(a);
    lt_s256 right = s256_from_decimal(b);
    lt_u256 product;
    if (!u256_mul(left.mag, right.mag, &product)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_s256 num;
    num.mag = product;
    num.neg = (left.neg != right.neg) && !u256_is_zero(product);
    uint8_t target = (uint8_t)scale;
    unsigned sum_scale = (unsigned)a.scale + (unsigned)b.scale;
    if ((unsigned)scale >= sum_scale) {
        unsigned diff = (unsigned)scale - sum_scale;
        return finish_scaled_exact(num, diff, target, out, err);
    }
    unsigned diff = sum_scale - (unsigned)scale;
    lt_u256 den;
    if (!u256_pow10(diff, &den)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_s256 rounded;
    if (!round_ratio(num, den, mode, &rounded)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    return finish_round(rounded, target, out, err);
}

bool lt_decimal_div_round(lt_decimal a, lt_decimal b, int64_t scale,
                          lt_rounding mode, lt_decimal *out,
                          lt_num_error *err) {
    if (!lt_decimal_valid(a) || !lt_decimal_valid(b) ||
        !round_args_valid(scale, mode)) {
        return decimal_fail(err, LT_NUM_SCALE_OVERFLOW);
    }
    lt_s256 left = s256_from_decimal(a);
    lt_s256 right = s256_from_decimal(b);
    if (u256_is_zero(right.mag)) {
        return decimal_fail(err, LT_NUM_DIVISION_BY_ZERO);
    }
    uint8_t target = (uint8_t)scale;
    if (u256_is_zero(left.mag)) {
        lt_s256 zero;
        zero.mag = u256_zero();
        zero.neg = false;
        if (out != NULL) *out = dec_from_s256(zero, target);
        return true;
    }
    int exponent = (int)b.scale + (int)scale - (int)a.scale;
    bool negative = left.neg != right.neg;
    if (exponent >= 0) {
        lt_u256 factor;
        if (!u256_pow10((unsigned)exponent, &factor)) {
            return decimal_fail(err, LT_NUM_OVERFLOW);
        }
        lt_u256 numerator;
        if (!u256_mul(left.mag, factor, &numerator)) {
            return decimal_fail(err, LT_NUM_OVERFLOW);
        }
        lt_s256 num;
        num.mag = numerator;
        num.neg = negative && !u256_is_zero(numerator);
        lt_s256 rounded;
        if (!round_ratio(num, right.mag, mode, &rounded)) {
            return decimal_fail(err, LT_NUM_OVERFLOW);
        }
        return finish_round(rounded, target, out, err);
    }
    lt_u256 factor;
    if (!u256_pow10((unsigned)(-exponent), &factor)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_u256 denominator;
    if (!u256_mul(right.mag, factor, &denominator)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    lt_s256 num;
    num.mag = left.mag;
    num.neg = negative && !u256_is_zero(left.mag);
    lt_s256 rounded;
    if (!round_ratio(num, denominator, mode, &rounded)) {
        return decimal_fail(err, LT_NUM_OVERFLOW);
    }
    return finish_round(rounded, target, out, err);
}

/* --- parsing -------------------------------------------------------------- */

static bool ascii_digit(char c) {
    return c >= '0' && c <= '9';
}

static char combined_digit(const char *int_part, size_t int_len,
                           const char *frac_part, size_t frac_len,
                           size_t index) {
    (void)frac_len;
    if (index < int_len) return int_part[index];
    return frac_part[index - int_len];
}

static bool parse_digit_range(const char *int_part, size_t int_len,
                              const char *frac_part, size_t frac_len,
                              size_t start, size_t count, lt_u256 *out) {
    lt_u256 value = u256_zero();
    for (size_t i = 0; i < count; i++) {
        char c = combined_digit(int_part, int_len, frac_part, frac_len,
                                start + i);
        if (!u256_mul_small(value, 10, &value)) return false;
        lt_u256 digit = u256_from_u64((uint64_t)(c - '0'));
        if (!u256_add_checked(value, digit, &value)) return false;
    }
    *out = value;
    return true;
}

bool lt_decimal_parse(const char *text, lt_decimal *out) {
    if (text == NULL || out == NULL) return false;
    const char *p = text;
    bool negative = false;
    if (*p == '+' || *p == '-') {
        negative = *p == '-';
        p++;
    }
    const char *int_part = p;
    while (ascii_digit(*p)) p++;
    size_t int_len = (size_t)(p - int_part);
    if (int_len == 0) return false;

    const char *frac_part = p;
    size_t frac_len = 0;
    if (*p == '.') {
        p++;
        frac_part = p;
        while (ascii_digit(*p)) p++;
        frac_len = (size_t)(p - frac_part);
        if (frac_len == 0) return false;
    }

    int64_t exponent = 0;
    if (*p == 'e' || *p == 'E') {
        p++;
        bool exp_negative = false;
        if (*p == '+' || *p == '-') {
            exp_negative = *p == '-';
            p++;
        }
        const char *exp_digits = p;
        while (ascii_digit(*p)) p++;
        size_t exp_len = (size_t)(p - exp_digits);
        if (exp_len == 0) return false;
        size_t skip = 0;
        while (skip < exp_len && exp_digits[skip] == '0') skip++;
        size_t significant = exp_len - skip;
        int64_t magnitude = 0;
        if (significant > 12) {
            magnitude = 1000000000000LL;
        } else {
            for (size_t i = skip; i < exp_len; i++) {
                magnitude = magnitude * 10 + (exp_digits[i] - '0');
            }
        }
        exponent = (exp_negative && magnitude != 0) ? -magnitude : magnitude;
    }
    if (*p != '\0') return false;

    if (frac_len > (size_t)(INT64_MAX / 2)) return false;
    int64_t scale = (int64_t)frac_len - exponent;

    size_t total = int_len + frac_len;
    size_t start = 0;
    while (start < total &&
           combined_digit(int_part, int_len, frac_part, frac_len, start) ==
               '0') {
        start++;
    }
    if (start == total) {
        uint8_t zero_scale;
        if (scale < 0) {
            zero_scale = 0;
        } else if (scale > (int64_t)LT_DECIMAL_MAX_SCALE) {
            zero_scale = (uint8_t)LT_DECIMAL_MAX_SCALE;
        } else {
            zero_scale = (uint8_t)scale;
        }
        lt_s256 zero;
        zero.mag = u256_zero();
        zero.neg = false;
        *out = dec_from_s256(zero, zero_scale);
        return true;
    }

    size_t digits_len = total - start;
    lt_u256 magnitude;
    uint8_t out_scale;
    if (scale < 0) {
        int64_t shift = -scale;
        if (shift > 39) return false;
        if (digits_len > (size_t)(39 - (int)(shift))) return false;
        if (!parse_digit_range(int_part, int_len, frac_part, frac_len,
                               start, digits_len, &magnitude)) {
            return false;
        }
        lt_u256 factor;
        if (!u256_pow10((unsigned)shift, &factor)) return false;
        lt_u256 scaled;
        if (!u256_mul(magnitude, factor, &scaled)) return false;
        magnitude = scaled;
        out_scale = 0;
    } else if (scale <= (int64_t)LT_DECIMAL_MAX_SCALE) {
        if (digits_len > 39) return false;
        if (!parse_digit_range(int_part, int_len, frac_part, frac_len,
                               start, digits_len, &magnitude)) {
            return false;
        }
        out_scale = (uint8_t)scale;
    } else {
        int64_t excess = scale - (int64_t)LT_DECIMAL_MAX_SCALE;
        if (excess > (int64_t)digits_len) return false;
        size_t trailing = 0;
        while (trailing < digits_len &&
               combined_digit(int_part, int_len, frac_part, frac_len,
                              total - 1 - trailing) == '0') {
            trailing++;
        }
        if ((size_t)excess > trailing) return false;
        size_t kept = digits_len - (size_t)excess;
        if (kept > 39) return false;
        if (!parse_digit_range(int_part, int_len, frac_part, frac_len,
                               start, kept, &magnitude)) {
            return false;
        }
        out_scale = (uint8_t)LT_DECIMAL_MAX_SCALE;
    }

    if (!mag_fits_i128(magnitude, negative)) return false;
    lt_s256 result;
    result.mag = magnitude;
    result.neg = negative && !u256_is_zero(magnitude);
    *out = dec_from_s256(result, out_scale);
    return true;
}

/* --- formatting / JSON / comparison -------------------------------------- */

static void render_decimal(lt_decimal d, char *out, bool json) {
    lt_s256 value = s256_from_decimal(d);
    char digits[48];
    size_t count = 0;
    lt_u256 mag = value.mag;
    if (u256_is_zero(mag)) {
        digits[count++] = '0';
    } else {
        while (!u256_is_zero(mag)) {
            uint32_t rem = u256_div_small(&mag, 10);
            digits[count++] = (char)('0' + (int)rem);
        }
    }

    size_t pos = 0;
    if (value.neg) out[pos++] = '-';
    unsigned scale = d.scale;
    if (scale == 0) {
        for (size_t i = count; i > 0; i--) out[pos++] = digits[i - 1];
        if (json) {
            out[pos++] = 'e';
            out[pos++] = '0';
        }
    } else if (count <= scale) {
        out[pos++] = '0';
        out[pos++] = '.';
        for (size_t i = 0; i < scale - count; i++) out[pos++] = '0';
        for (size_t i = count; i > 0; i--) out[pos++] = digits[i - 1];
    } else {
        for (size_t i = count; i > scale; i--) out[pos++] = digits[i - 1];
        out[pos++] = '.';
        for (size_t i = scale; i > 0; i--) out[pos++] = digits[i - 1];
    }
    out[pos] = '\0';
}

static bool copy_text(const char *text, char *buf, size_t cap) {
    if (buf == NULL || cap == 0) return false;
    size_t len = strlen(text);
    if (len < cap) {
        memcpy(buf, text, len + 1);
        return true;
    }
    memcpy(buf, text, cap - 1);
    buf[cap - 1] = '\0';
    return false;
}

bool lt_decimal_format(lt_decimal d, char *buf, size_t cap) {
    if (buf == NULL || cap == 0) return false;
    if (!lt_decimal_valid(d)) {
        buf[0] = '\0';
        return false;
    }
    char text[64];
    render_decimal(d, text, false);
    return copy_text(text, buf, cap);
}

bool lt_decimal_json_string(lt_decimal d, char *buf, size_t cap) {
    if (buf == NULL || cap == 0) return false;
    if (!lt_decimal_valid(d)) {
        buf[0] = '\0';
        return false;
    }
    char text[64];
    render_decimal(d, text, true);
    return copy_text(text, buf, cap);
}

int lt_decimal_cmp(lt_decimal a, lt_decimal b) {
    if (!lt_decimal_valid(a) || !lt_decimal_valid(b)) return 0;
    lt_s256 left = s256_from_decimal(a);
    lt_s256 right = s256_from_decimal(b);
    unsigned common = a.scale > b.scale ? a.scale : b.scale;
    if (!s256_scale10(left, common - a.scale, &left)) return 0;
    if (!s256_scale10(right, common - b.scale, &right)) return 0;
    return s256_cmp(left, right);
}

bool lt_decimal_eq(lt_decimal a, lt_decimal b) {
    return lt_decimal_cmp(a, b) == 0;
}

/* --- checked Int arithmetic --------------------------------------------- */

static bool lt_int_from_decimal(lt_decimal d, int64_t *out, lt_num_error *err) {
    if (!lt_decimal_to_i64(d, out)) {
        if (err != NULL) *err = LT_NUM_OVERFLOW;
        return false;
    }
    return true;
}

bool lt_int_add(int64_t a, int64_t b, int64_t *out, lt_num_error *err) {
    lt_decimal d;
    if (!lt_decimal_add(lt_decimal_from_i64(a), lt_decimal_from_i64(b), &d, err)) return false;
    return lt_int_from_decimal(d, out, err);
}

bool lt_int_sub(int64_t a, int64_t b, int64_t *out, lt_num_error *err) {
    lt_decimal d;
    if (!lt_decimal_sub(lt_decimal_from_i64(a), lt_decimal_from_i64(b), &d, err)) return false;
    return lt_int_from_decimal(d, out, err);
}

bool lt_int_mul(int64_t a, int64_t b, int64_t *out, lt_num_error *err) {
    lt_decimal d;
    if (!lt_decimal_mul(lt_decimal_from_i64(a), lt_decimal_from_i64(b), &d, err)) return false;
    return lt_int_from_decimal(d, out, err);
}

bool lt_int_div(int64_t a, int64_t b, int64_t *out, lt_num_error *err) {
    if (b == 0) {
        if (err != NULL) *err = LT_NUM_DIVISION_BY_ZERO;
        return false;
    }
    if (a == INT64_MIN && b == -1) {
        if (err != NULL) *err = LT_NUM_OVERFLOW;
        return false;
    }
    *out = a / b;
    return true;
}

bool lt_int_rem(int64_t a, int64_t b, int64_t *out, lt_num_error *err) {
    if (b == 0) {
        if (err != NULL) *err = LT_NUM_DIVISION_BY_ZERO;
        return false;
    }
    if (a == INT64_MIN && b == -1) {
        *out = 0;
        return true;
    }
    *out = a % b;
    return true;
}

bool lt_int_neg(int64_t a, int64_t *out, lt_num_error *err) {
    if (a == INT64_MIN) {
        if (err != NULL) *err = LT_NUM_OVERFLOW;
        return false;
    }
    *out = -a;
    return true;
}

bool lt_utf8_parse_decimal(lt_utf8 value, lt_decimal *out) {
    char *text = utf8_to_cstr(value);
    return lt_decimal_parse(text, out);
}

/* --- fixed-scale Decimal<S, W> helpers ---------------------------------- */

static lt_decimal fx_to_legacy(lt_i128 value, uint8_t scale) {
    lt_decimal out;
    out.lo = value.lo;
    out.hi = (int64_t)value.hi;
    out.scale = scale;
    return out;
}

static lt_i128 fx_from_legacy(lt_decimal value) {
    lt_i128 out;
    out.lo = value.lo;
    out.hi = (uint64_t)value.hi;
    return out;
}

static bool fx_fits_bits(lt_i128 value, int bits) {
    if (bits >= 128) return true;
    uint64_t low = value.lo;
    uint64_t expected = (low >> 63) ? ~0ULL : 0ULL;
    return value.hi == expected;
}

static bool fx_out(lt_decimal value, int bits, lt_i128 *out, lt_num_error *err) {
    lt_i128 coef = fx_from_legacy(value);
    if (!fx_fits_bits(coef, bits)) {
        *err = LT_NUM_OVERFLOW;
        return false;
    }
    *out = coef;
    return true;
}

bool lt_decimal_fx_from_int(lt_i128 value, bool source_signed, int scale, int bits,
                            lt_i128 *out, lt_num_error *err) {
    if (!source_signed && (value.hi >> 63) != 0) {
        *err = LT_NUM_OVERFLOW;
        return false;
    }
    lt_decimal d = fx_to_legacy(value, 0);
    lt_decimal ten = lt_decimal_from_i64(10);
    for (int i = 0; i < scale; i++) {
        lt_decimal next;
        if (!lt_decimal_mul(d, ten, &next, err)) return false;
        d = next;
    }
    return fx_out(d, bits, out, err);
}

bool lt_decimal_fx_add(lt_i128 a, lt_i128 b, int scale, int bits,
                       lt_i128 *out, lt_num_error *err) {
    lt_decimal da = fx_to_legacy(a, (uint8_t)scale);
    lt_decimal db = fx_to_legacy(b, (uint8_t)scale);
    lt_decimal res;
    if (!lt_decimal_add(da, db, &res, err)) return false;
    return fx_out(res, bits, out, err);
}

bool lt_decimal_fx_sub(lt_i128 a, lt_i128 b, int scale, int bits,
                       lt_i128 *out, lt_num_error *err) {
    lt_decimal da = fx_to_legacy(a, (uint8_t)scale);
    lt_decimal db = fx_to_legacy(b, (uint8_t)scale);
    lt_decimal res;
    if (!lt_decimal_sub(da, db, &res, err)) return false;
    return fx_out(res, bits, out, err);
}

bool lt_decimal_fx_mul(lt_i128 a, lt_i128 b, int s1, int s2, int bits,
                       lt_i128 *out, lt_num_error *err) {
    lt_decimal da = fx_to_legacy(a, (uint8_t)s1);
    lt_decimal db = fx_to_legacy(b, (uint8_t)s2);
    lt_decimal res;
    if (!lt_decimal_mul(da, db, &res, err)) return false;
    return fx_out(res, bits, out, err);
}

bool lt_decimal_fx_div(lt_i128 a, lt_i128 b, int scale, int bits,
                       lt_i128 *out, lt_num_error *err) {
    lt_decimal da = fx_to_legacy(a, (uint8_t)scale);
    lt_decimal db = fx_to_legacy(b, (uint8_t)scale);
    lt_decimal res;
    if (!lt_decimal_div(da, db, &res, err)) return false;
    if ((int)res.scale != scale) {
        *err = LT_NUM_SCALE_OVERFLOW;
        return false;
    }
    return fx_out(res, bits, out, err);
}

bool lt_decimal_fx_rem(lt_i128 a, lt_i128 b, int scale, int bits,
                       lt_i128 *out, lt_num_error *err) {
    lt_decimal da = fx_to_legacy(a, (uint8_t)scale);
    lt_decimal db = fx_to_legacy(b, (uint8_t)scale);
    lt_decimal res;
    if (!lt_decimal_rem(da, db, &res, err)) return false;
    return fx_out(res, bits, out, err);
}

bool lt_decimal_fx_neg(lt_i128 a, int scale, int bits,
                       lt_i128 *out, lt_num_error *err) {
    lt_decimal d = fx_to_legacy(a, (uint8_t)scale);
    lt_decimal res;
    if (!lt_decimal_neg(d, &res, err)) return false;
    return fx_out(res, bits, out, err);
}

bool lt_decimal_fx_abs(lt_i128 a, int scale, int bits,
                       lt_i128 *out, lt_num_error *err) {
    lt_decimal d = fx_to_legacy(a, (uint8_t)scale);
    lt_decimal res;
    if (!lt_decimal_abs(d, &res, err)) return false;
    return fx_out(res, bits, out, err);
}

bool lt_decimal_fx_round(lt_i128 value, int from_scale, int to_scale, int to_bits,
                         lt_rounding mode, lt_i128 *out, lt_num_error *err) {
    lt_decimal d = fx_to_legacy(value, (uint8_t)from_scale);
    lt_decimal res;
    if (!lt_decimal_round(d, to_scale, mode, &res, err)) return false;
    return fx_out(res, to_bits, out, err);
}

bool lt_decimal_fx_add_round(lt_i128 a, lt_i128 b, int s1, int s2, int to_scale,
                             int to_bits, lt_rounding mode, lt_i128 *out, lt_num_error *err) {
    lt_decimal da = fx_to_legacy(a, (uint8_t)s1);
    lt_decimal db = fx_to_legacy(b, (uint8_t)s2);
    lt_decimal res;
    if (!lt_decimal_add_round(da, db, to_scale, mode, &res, err)) return false;
    return fx_out(res, to_bits, out, err);
}

bool lt_decimal_fx_sub_round(lt_i128 a, lt_i128 b, int s1, int s2, int to_scale,
                             int to_bits, lt_rounding mode, lt_i128 *out, lt_num_error *err) {
    lt_decimal da = fx_to_legacy(a, (uint8_t)s1);
    lt_decimal db = fx_to_legacy(b, (uint8_t)s2);
    lt_decimal res;
    if (!lt_decimal_sub_round(da, db, to_scale, mode, &res, err)) return false;
    return fx_out(res, to_bits, out, err);
}

bool lt_decimal_fx_mul_round(lt_i128 a, lt_i128 b, int s1, int s2, int to_scale,
                             int to_bits, lt_rounding mode, lt_i128 *out, lt_num_error *err) {
    lt_decimal da = fx_to_legacy(a, (uint8_t)s1);
    lt_decimal db = fx_to_legacy(b, (uint8_t)s2);
    lt_decimal res;
    if (!lt_decimal_mul_round(da, db, to_scale, mode, &res, err)) return false;
    return fx_out(res, to_bits, out, err);
}

bool lt_decimal_fx_div_round(lt_i128 a, lt_i128 b, int s1, int s2, int to_scale,
                             int to_bits, lt_rounding mode, lt_i128 *out, lt_num_error *err) {
    lt_decimal da = fx_to_legacy(a, (uint8_t)s1);
    lt_decimal db = fx_to_legacy(b, (uint8_t)s2);
    lt_decimal res;
    if (!lt_decimal_div_round(da, db, to_scale, mode, &res, err)) return false;
    return fx_out(res, to_bits, out, err);
}

static bool fx_mul_pow10(lt_i128 value, int times, lt_i128 *out, lt_num_error *err) {
    lt_decimal d = fx_to_legacy(value, 0);
    lt_decimal ten = lt_decimal_from_i64(10);
    for (int i = 0; i < times; i++) {
        lt_decimal next;
        if (!lt_decimal_mul(d, ten, &next, err)) return false;
        d = next;
    }
    *out = fx_from_legacy(d);
    return true;
}

bool lt_decimal_fx_parse(const uint8_t *data, size_t len, int scale, int bits,
                         lt_i128 *out) {
    if (data == NULL) len = 0;
    if (memchr(data, 0, len) != NULL) return false;
    char *text = (char *)lt_alloc(len + 1);
    if (len > 0) memcpy(text, data, len);
    text[len] = '\0';
    lt_decimal d;
    if (!lt_decimal_parse(text, &d)) return false;
    lt_i128 coef = fx_from_legacy(d);
    if ((int)d.scale > scale) {
        lt_i128 ten = lt_i128_from_i64(10);
        lt_num_error err;
        for (int i = 0; i < (int)d.scale - scale; i++) {
            lt_i128 q, r;
            if (!lt_fixed_i128_div(coef, ten, &q, &err)) return false;
            if (!lt_fixed_i128_rem(coef, ten, &r, &err)) return false;
            if (r.lo != 0 || r.hi != 0) return false;
            coef = q;
        }
    } else if ((int)d.scale < scale) {
        lt_i128 next;
        lt_num_error err;
        if (!fx_mul_pow10(coef, scale - (int)d.scale, &next, &err)) return false;
        coef = next;
    }
    if (!fx_fits_bits(coef, bits)) return false;
    *out = coef;
    return true;
}

lt_utf8 lt_decimal_fx_disp(lt_i128 coef, int scale) {
    lt_decimal d = fx_to_legacy(coef, (uint8_t)scale);
    char tmp[128];
    lt_buf buf = lt_buf_new();
    if (lt_decimal_format(d, tmp, sizeof tmp)) {
        lt_buf_cstr(&buf, tmp);
    } else {
        lt_buf_cstr(&buf, "?");
    }
    return lt_buf_finish_utf8(&buf);
}
