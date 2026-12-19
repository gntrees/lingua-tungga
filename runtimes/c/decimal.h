// Lingua Tungga C runtime (decimal domain).
#ifndef LT_DECIMAL_H
#define LT_DECIMAL_H

#include "lt_core.h"

/* --- Decimal: signed i128 coefficient, scale 0..=28 -------------------- */
/* Value = coefficient x 10^-scale, where the coefficient is a full signed
 * 128-bit two's-complement integer. `lt_decimal_valid` checks the scale; the
 * coefficient field pair can represent every i128 value including MIN. */
typedef struct {
    uint64_t lo;
    int64_t hi;
    uint8_t scale;
} lt_decimal;

typedef enum {
    LT_NUM_DIVISION_BY_ZERO,
    LT_NUM_OVERFLOW,
    LT_NUM_SCALE_OVERFLOW,
    LT_NUM_NON_TERMINATING
} lt_num_error;

typedef enum {
    LT_ROUND_HALF_EVEN,
    LT_ROUND_HALF_UP,
    LT_ROUND_TRUNC,
    LT_ROUND_FLOOR,
    LT_ROUND_CEIL
} lt_rounding;

bool lt_decimal_valid(lt_decimal d);
const char *lt_num_error_display(lt_num_error error);
const char *lt_rounding_display(lt_rounding mode);

/* --- conversion and inspection ----------------------------------------- */
lt_decimal lt_decimal_from_i64(int64_t value);
/* True only when d is an exact integer that fits in i64. */
bool lt_decimal_to_i64(lt_decimal d, int64_t *out);
int64_t lt_decimal_scale(lt_decimal d);

/* --- checked exact arithmetic ------------------------------------------ */
/* Return true and write *out on success; return false and write *err on
 * failure. Inputs must have scale <= 28. */
bool lt_decimal_add(lt_decimal a, lt_decimal b, lt_decimal *out, lt_num_error *err);
bool lt_decimal_sub(lt_decimal a, lt_decimal b, lt_decimal *out, lt_num_error *err);
bool lt_decimal_mul(lt_decimal a, lt_decimal b, lt_decimal *out, lt_num_error *err);
bool lt_decimal_div(lt_decimal a, lt_decimal b, lt_decimal *out, lt_num_error *err);
bool lt_decimal_rem(lt_decimal a, lt_decimal b, lt_decimal *out, lt_num_error *err);
bool lt_decimal_neg(lt_decimal d, lt_decimal *out, lt_num_error *err);
bool lt_decimal_abs(lt_decimal d, lt_decimal *out, lt_num_error *err);

/* --- explicit rounding -------------------------------------------------- */
/* `scale` must be in 0..=28, otherwise ScaleOverflow. Results are stored
 * with exactly the requested scale (zero-padded). */
bool lt_decimal_round(lt_decimal d, int64_t scale, lt_rounding mode,
                      lt_decimal *out, lt_num_error *err);
bool lt_decimal_add_round(lt_decimal a, lt_decimal b, int64_t scale,
                          lt_rounding mode, lt_decimal *out, lt_num_error *err);
bool lt_decimal_sub_round(lt_decimal a, lt_decimal b, int64_t scale,
                          lt_rounding mode, lt_decimal *out, lt_num_error *err);
bool lt_decimal_mul_round(lt_decimal a, lt_decimal b, int64_t scale,
                          lt_rounding mode, lt_decimal *out, lt_num_error *err);
bool lt_decimal_div_round(lt_decimal a, lt_decimal b, int64_t scale,
                          lt_rounding mode, lt_decimal *out, lt_num_error *err);

/* --- parse, format, JSON, comparison ----------------------------------- */
/* Parse optional sign, digits, optional .digits, optional e/E exponent;
 * no underscores. Trims only excess trailing zeros to reach scale 28 and
 * never rounds. Returns false for invalid or unrepresentable input. */
bool lt_decimal_parse(const char *text, lt_decimal *out);

/* Format preserving scale, with no negative zero. If the buffer is too
 * small, writes a NUL-terminated prefix and returns false. */
bool lt_decimal_format(lt_decimal d, char *buf, size_t cap);

/* JSON form: scale > 0 preserves the decimal point, scale 0 appends "e0"
 * (for example 1000e0), with the same buffer behaviour as format. */
bool lt_decimal_json_string(lt_decimal d, char *buf, size_t cap);

/* Numeric comparison ignoring stored scale: -1, 0, or 1. */
int lt_decimal_cmp(lt_decimal a, lt_decimal b);
bool lt_decimal_eq(lt_decimal a, lt_decimal b);

/* --- checked Int arithmetic (i64) --------------------------------------- */
bool lt_int_add(int64_t a, int64_t b, int64_t *out, lt_num_error *err);
bool lt_int_sub(int64_t a, int64_t b, int64_t *out, lt_num_error *err);
bool lt_int_mul(int64_t a, int64_t b, int64_t *out, lt_num_error *err);
bool lt_int_div(int64_t a, int64_t b, int64_t *out, lt_num_error *err);
bool lt_int_rem(int64_t a, int64_t b, int64_t *out, lt_num_error *err);
bool lt_int_neg(int64_t a, int64_t *out, lt_num_error *err);

/* --- fixed-scale Decimal<S, W> named monomorphic types ----------------- */
typedef struct { int64_t coef; } lt_decimal_0_i64;
typedef struct { lt_i128 coef; } lt_decimal_0_i128;
typedef struct { int64_t coef; } lt_decimal_1_i64;
typedef struct { lt_i128 coef; } lt_decimal_1_i128;
typedef struct { int64_t coef; } lt_decimal_2_i64;
typedef struct { lt_i128 coef; } lt_decimal_2_i128;
typedef struct { int64_t coef; } lt_decimal_3_i64;
typedef struct { lt_i128 coef; } lt_decimal_3_i128;
typedef struct { int64_t coef; } lt_decimal_4_i64;
typedef struct { lt_i128 coef; } lt_decimal_4_i128;
typedef struct { int64_t coef; } lt_decimal_5_i64;
typedef struct { lt_i128 coef; } lt_decimal_5_i128;
typedef struct { int64_t coef; } lt_decimal_6_i64;
typedef struct { lt_i128 coef; } lt_decimal_6_i128;
typedef struct { int64_t coef; } lt_decimal_7_i64;
typedef struct { lt_i128 coef; } lt_decimal_7_i128;
typedef struct { int64_t coef; } lt_decimal_8_i64;
typedef struct { lt_i128 coef; } lt_decimal_8_i128;
typedef struct { int64_t coef; } lt_decimal_9_i64;
typedef struct { lt_i128 coef; } lt_decimal_9_i128;
typedef struct { int64_t coef; } lt_decimal_10_i64;
typedef struct { lt_i128 coef; } lt_decimal_10_i128;
typedef struct { int64_t coef; } lt_decimal_11_i64;
typedef struct { lt_i128 coef; } lt_decimal_11_i128;
typedef struct { int64_t coef; } lt_decimal_12_i64;
typedef struct { lt_i128 coef; } lt_decimal_12_i128;
typedef struct { int64_t coef; } lt_decimal_13_i64;
typedef struct { lt_i128 coef; } lt_decimal_13_i128;
typedef struct { int64_t coef; } lt_decimal_14_i64;
typedef struct { lt_i128 coef; } lt_decimal_14_i128;
typedef struct { int64_t coef; } lt_decimal_15_i64;
typedef struct { lt_i128 coef; } lt_decimal_15_i128;
typedef struct { int64_t coef; } lt_decimal_16_i64;
typedef struct { lt_i128 coef; } lt_decimal_16_i128;
typedef struct { int64_t coef; } lt_decimal_17_i64;
typedef struct { lt_i128 coef; } lt_decimal_17_i128;
typedef struct { int64_t coef; } lt_decimal_18_i64;
typedef struct { lt_i128 coef; } lt_decimal_18_i128;
typedef struct { int64_t coef; } lt_decimal_19_i64;
typedef struct { lt_i128 coef; } lt_decimal_19_i128;
typedef struct { int64_t coef; } lt_decimal_20_i64;
typedef struct { lt_i128 coef; } lt_decimal_20_i128;
typedef struct { int64_t coef; } lt_decimal_21_i64;
typedef struct { lt_i128 coef; } lt_decimal_21_i128;
typedef struct { int64_t coef; } lt_decimal_22_i64;
typedef struct { lt_i128 coef; } lt_decimal_22_i128;
typedef struct { int64_t coef; } lt_decimal_23_i64;
typedef struct { lt_i128 coef; } lt_decimal_23_i128;
typedef struct { int64_t coef; } lt_decimal_24_i64;
typedef struct { lt_i128 coef; } lt_decimal_24_i128;
typedef struct { int64_t coef; } lt_decimal_25_i64;
typedef struct { lt_i128 coef; } lt_decimal_25_i128;
typedef struct { int64_t coef; } lt_decimal_26_i64;
typedef struct { lt_i128 coef; } lt_decimal_26_i128;
typedef struct { int64_t coef; } lt_decimal_27_i64;
typedef struct { lt_i128 coef; } lt_decimal_27_i128;
typedef struct { int64_t coef; } lt_decimal_28_i64;
typedef struct { lt_i128 coef; } lt_decimal_28_i128;
bool lt_decimal_fx_from_int(lt_i128 value, bool source_signed, int scale, int bits,
                            lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_add(lt_i128 a, lt_i128 b, int scale, int bits,
                       lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_sub(lt_i128 a, lt_i128 b, int scale, int bits,
                       lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_mul(lt_i128 a, lt_i128 b, int s1, int s2, int bits,
                       lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_div(lt_i128 a, lt_i128 b, int scale, int bits,
                       lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_rem(lt_i128 a, lt_i128 b, int scale, int bits,
                       lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_neg(lt_i128 a, int scale, int bits,
                       lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_abs(lt_i128 a, int scale, int bits,
                       lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_round(lt_i128 value, int from_scale, int to_scale, int to_bits,
                         lt_rounding mode, lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_add_round(lt_i128 a, lt_i128 b, int s1, int s2, int to_scale,
                             int to_bits, lt_rounding mode, lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_sub_round(lt_i128 a, lt_i128 b, int s1, int s2, int to_scale,
                             int to_bits, lt_rounding mode, lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_mul_round(lt_i128 a, lt_i128 b, int s1, int s2, int to_scale,
                             int to_bits, lt_rounding mode, lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_div_round(lt_i128 a, lt_i128 b, int s1, int s2, int to_scale,
                             int to_bits, lt_rounding mode, lt_i128 *out, lt_num_error *err);
bool lt_decimal_fx_parse(const uint8_t *data, size_t len, int scale, int bits,
                         lt_i128 *out);
lt_utf8 lt_decimal_fx_disp(lt_i128 coef, int scale);

#endif
