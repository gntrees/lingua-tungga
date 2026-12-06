// Lingua Tungga C runtime. Generated code links this file and includes
// lt_api.h for contract types.
#ifndef LT_RUNTIME_H
#define LT_RUNTIME_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* --- arena ------------------------------------------------------------- */
void *lt_alloc(size_t bytes);
void *lt_alloc_zeroed(size_t bytes);
void lt_arena_reset(void);

/* --- strings ----------------------------------------------------------- */
typedef struct {
    const char *ptr;
    size_t bytes;
} lt_str;

lt_str lt_str_lit(const char *ptr, size_t bytes);
lt_str lt_str_cstr(const char *ptr);
size_t lt_str_len(lt_str value); /* Unicode code points */
lt_str lt_str_slice(lt_str value, int64_t start, int64_t count);
int lt_str_cmp(lt_str left, lt_str right);
bool lt_str_eq(lt_str left, lt_str right);
lt_str lt_str_concat(lt_str left, lt_str right);
lt_str lt_str_from_buf(char *ptr, size_t bytes);

/* --- string builder ---------------------------------------------------- */
typedef struct {
    char *data;
    size_t len;
    size_t cap;
} lt_buf;

lt_buf lt_buf_new(void);
void lt_buf_str(lt_buf *buf, lt_str value);
void lt_buf_cstr(lt_buf *buf, const char *value);
void lt_buf_char(lt_buf *buf, uint32_t code_point);
void lt_buf_i64(lt_buf *buf, int64_t value);
void lt_buf_f64(lt_buf *buf, double value);
void lt_buf_bool(lt_buf *buf, bool value);
lt_str lt_buf_finish(lt_buf *buf);

/* --- display ----------------------------------------------------------- */
lt_str lt_disp_i64(int64_t value);
lt_str lt_disp_f64(double value);
lt_str lt_disp_bool(bool value);
lt_str lt_disp_str(lt_str value);
lt_str lt_disp_unit(void);

/* --- Int: i64 two's-complement wrapping -------------------------------- */
int64_t lt_iadd(int64_t a, int64_t b);
int64_t lt_isub(int64_t a, int64_t b);
int64_t lt_imul(int64_t a, int64_t b);
int64_t lt_idiv(int64_t a, int64_t b);
int64_t lt_irem(int64_t a, int64_t b);
int64_t lt_ineg(int64_t value);

/* --- Float ------------------------------------------------------------- */
double lt_fdiv(double a, double b);
double lt_frem(double a, double b);
bool lt_feq(double a, double b);

/* --- math -------------------------------------------------------------- */
double lt_math_abs(double value);
double lt_math_floor(double value);
double lt_math_ceil(double value);
double lt_math_round(double value);
double lt_math_sqrt(double value);
double lt_math_pow(double base, double exponent);
double lt_math_min(double a, double b);
double lt_math_max(double a, double b);
double lt_math_pi(void);

/* --- Str stdlib -------------------------------------------------------- */
lt_str lt_str_trim(lt_str value);
lt_str lt_str_lower(lt_str value);
lt_str lt_str_upper(lt_str value);
bool lt_str_starts_with(lt_str value, lt_str prefix);
bool lt_str_ends_with(lt_str value, lt_str suffix);
bool lt_str_contains(lt_str value, lt_str needle);
lt_str lt_str_replace(lt_str value, lt_str from, lt_str to);

/* --- tests ------------------------------------------------------------- */
void lt_expect_eq_i64(int64_t left, int64_t right, const char *where);
void lt_expect_ne_i64(int64_t left, int64_t right, const char *where);
void lt_expect_eq_f64(double left, double right, const char *where);
void lt_expect_ne_f64(double left, double right, const char *where);
void lt_expect_eq_str(lt_str left, lt_str right, const char *where);
void lt_expect_ne_str(lt_str left, lt_str right, const char *where);
void lt_expect_eq_bool(bool left, bool right, const char *where);
void lt_expect_ne_bool(bool left, bool right, const char *where);
void lt_expect_true(bool value, const char *where);
void lt_expect_false(bool value, const char *where);
int lt_test_failures(void);

#endif
