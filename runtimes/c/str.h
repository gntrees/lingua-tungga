// Lingua Tungga C runtime (str domain).
#ifndef LT_STR_H
#define LT_STR_H

#include "lt_core.h"
#include "lt_list.h"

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
void lt_buf_bytes(lt_buf *buf, const char *data, size_t bytes);
void lt_buf_str(lt_buf *buf, lt_str value);
void lt_buf_cstr(lt_buf *buf, const char *value);
void lt_buf_char(lt_buf *buf, uint32_t code_point);
void lt_buf_i64(lt_buf *buf, int64_t value);
void lt_buf_bool(lt_buf *buf, bool value);
lt_str lt_buf_finish(lt_buf *buf);
lt_utf8 lt_buf_finish_utf8(lt_buf *buf);

/* --- standard output -------------------------------------------------- */
void lt_print(lt_str text);
void lt_validate_str(const char *value);

/* --- Str stdlib -------------------------------------------------------- */
lt_str lt_str_trim(lt_str value);
lt_str lt_str_lower(lt_str value);
lt_str lt_str_upper(lt_str value);
bool lt_str_starts_with(lt_str value, lt_str prefix);
bool lt_str_ends_with(lt_str value, lt_str suffix);
bool lt_str_contains(lt_str value, lt_str needle);
lt_str lt_str_replace(lt_str value, lt_str from, lt_str to);

/* --- string helpers ---------------------------------------------------- */
lt_str lt_str_trim_indent(lt_str value);
lt_list lt_str_split(lt_str value, lt_str separator);
lt_list lt_str_chars(lt_str value);
bool lt_str_char_at(lt_str value, int64_t index, lt_str *out);
bool lt_str_parse_i64(lt_str value, int64_t *out);

#endif
