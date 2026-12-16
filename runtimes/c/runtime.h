// Lingua Tungga C runtime. Generated code links this file and includes
// lt_api.h for contract types.
#ifndef LT_RUNTIME_H
#define LT_RUNTIME_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* --- arena ------------------------------------------------------------- */
/* One arena per thread. Values returned by generated `api` functions stay
 * valid until lt_arena_reset(); call it between independent batches, after
 * every value from the previous batch has been consumed. */
void *lt_alloc(size_t bytes);
void *lt_alloc_zeroed(size_t bytes);
void lt_arena_reset(void);

/* --- strings ----------------------------------------------------------- */
typedef struct {
    const char *ptr;
    size_t bytes;
} lt_str;

/* Byte-exact literal constructor; `text` must be a string literal or char array. */
#define LT_STR(text) ((lt_str){ (text), sizeof(text) - 1 })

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

/* --- standard output -------------------------------------------------- */
void lt_print(lt_str text);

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

/* --- control ----------------------------------------------------------- */
void lt_panic(const char *message);

/* --- immutable lists --------------------------------------------------- */
typedef struct {
    unsigned char *data;
    size_t len;
    size_t cap;
    size_t elem_size;
} lt_list;

lt_list lt_list_new(size_t elem_size);
lt_list lt_list_push(lt_list list, const void *elem);
void *lt_list_at(lt_list *list, size_t index);
size_t lt_list_len(const lt_list *list);
lt_list lt_list_copy(lt_list list);
lt_list lt_list_sort(lt_list list, int (*cmp)(const void *, const void *));
lt_list lt_list_reverse(lt_list list);
lt_list lt_list_concat(lt_list a, lt_list b);
bool lt_list_eq(lt_list a, lt_list b, size_t elem_size,
                bool (*eq)(const void *, const void *));
lt_str lt_list_disp(lt_list *list, lt_str (*disp)(const void *));

/* --- immutable maps ---------------------------------------------------- */
typedef struct {
    unsigned char *keys;
    unsigned char *vals;
    size_t len;
    size_t ksize;
    size_t vsize;
    bool (*eq)(const void *, const void *);
    int (*cmp)(const void *, const void *);
} lt_map;

lt_map lt_map_new(size_t ksize, size_t vsize,
                  bool (*eq)(const void *, const void *),
                  int (*cmp)(const void *, const void *));
lt_map lt_map_insert(lt_map map, const void *key, const void *value);
lt_map lt_map_remove(lt_map map, const void *key);
void *lt_map_get(lt_map *map, const void *key);
size_t lt_map_len(const lt_map *map);
lt_list lt_map_keys(lt_map *map);
lt_list lt_map_values(lt_map *map);
bool lt_map_eq(lt_map *a, lt_map *b, bool (*value_eq)(const void *, const void *));
lt_str lt_map_disp(lt_map *map, lt_str (*key_disp)(const void *),
                   lt_str (*value_disp)(const void *));

/* --- immutable dicts (insertion order) --------------------------------- */
typedef struct {
    lt_str *keys;
    unsigned char *vals;
    size_t len;
    size_t vsize;
} lt_dict;

lt_dict lt_dict_new(size_t vsize);
lt_dict lt_dict_insert(lt_dict dict, lt_str key, const void *value);
lt_dict lt_dict_remove(lt_dict dict, lt_str key);
void *lt_dict_get(lt_dict *dict, lt_str key);
size_t lt_dict_len(const lt_dict *dict);
lt_list lt_dict_keys(lt_dict *dict);
lt_list lt_dict_values(lt_dict *dict);
bool lt_dict_eq(lt_dict *a, lt_dict *b, bool (*value_eq)(const void *, const void *));
lt_str lt_dict_disp(lt_dict *dict, lt_str (*value_disp)(const void *));

/* --- immutable sets ---------------------------------------------------- */
typedef struct {
    unsigned char *data;
    size_t len;
    size_t elem_size;
    int (*cmp)(const void *, const void *);
} lt_set;

lt_set lt_set_new(size_t elem_size, int (*cmp)(const void *, const void *));
lt_set lt_set_insert(lt_set set, const void *elem);
lt_set lt_set_remove(lt_set set, const void *elem);
bool lt_set_contains(lt_set *set, const void *elem);
size_t lt_set_len(const lt_set *set);
lt_list lt_set_items(lt_set *set);
lt_set lt_set_union(lt_set a, lt_set b);
lt_set lt_set_intersect(lt_set a, lt_set b);
lt_set lt_set_difference(lt_set a, lt_set b);
bool lt_set_eq(lt_set *a, lt_set *b);
lt_str lt_set_disp(lt_set *set, lt_str (*elem_disp)(const void *));

/* --- string helpers ---------------------------------------------------- */
lt_str lt_str_trim_indent(lt_str value);
lt_list lt_str_split(lt_str value, lt_str separator);
lt_list lt_str_chars(lt_str value);
bool lt_str_char_at(lt_str value, int64_t index, lt_str *out);
bool lt_str_parse_i64(lt_str value, int64_t *out);
bool lt_str_parse_f64(lt_str value, double *out);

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
void lt_expect_true_str(bool value, lt_str detail, const char *where);
void lt_expect_false(bool value, const char *where);
int lt_test_failures(void);

#endif
