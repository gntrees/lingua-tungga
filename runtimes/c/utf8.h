// Lingua Tungga C runtime (text/utf8 domain).
#ifndef LT_UTF8_H
#define LT_UTF8_H

#include "lt_core.h"
#include "lt_list.h"
#include "lt_decimal.h"

/* Encoded text types are length-prefixed aggregates: U+0000 is data, not a
 * terminator. */
typedef struct {
    const uint8_t *data;
    size_t len;
} lt_ascii;

typedef struct {
    const uint8_t *data;
    size_t len;
} lt_utf8;

typedef struct {
    const uint16_t *data;
    size_t len;
} lt_utf16;

typedef struct {
    const uint32_t *data;
    size_t len;
} lt_utf32;

lt_ascii lt_ascii_lit(const uint8_t *ptr, size_t len);
lt_utf8 lt_utf8_lit(const char *ptr, size_t bytes);
lt_utf16 lt_utf16_lit(const uint16_t *ptr, size_t len);
lt_utf32 lt_utf32_lit(const uint32_t *ptr, size_t len);

/* Unit-level operations. */
uint64_t lt_ascii_len(lt_ascii value);
uint64_t lt_utf8_len(lt_utf8 value);
uint64_t lt_utf16_len(lt_utf16 value);
uint64_t lt_utf32_len(lt_utf32 value);
lt_ascii lt_ascii_slice(lt_ascii value, uint64_t start, uint64_t end);
lt_utf8 lt_utf8_slice(lt_utf8 value, uint64_t start, uint64_t end);
lt_utf16 lt_utf16_slice(lt_utf16 value, uint64_t start, uint64_t end);
lt_utf32 lt_utf32_slice(lt_utf32 value, uint64_t start, uint64_t end);
bool lt_ascii_get(lt_ascii value, uint64_t index, uint8_t *out);
bool lt_utf8_get(lt_utf8 value, uint64_t index, uint32_t *out);
bool lt_utf16_get(lt_utf16 value, uint64_t index, uint16_t *out);
bool lt_utf32_get(lt_utf32 value, uint64_t index, uint32_t *out);
bool lt_ascii_index(lt_ascii value, uint64_t index, lt_ascii *out);
bool lt_utf8_index(lt_utf8 value, uint64_t index, lt_utf8 *out);
bool lt_utf16_index(lt_utf16 value, uint64_t index, lt_utf16 *out);
bool lt_utf32_index(lt_utf32 value, uint64_t index, lt_utf32 *out);
lt_list lt_ascii_chars(lt_ascii value);
lt_list lt_utf8_chars(lt_utf8 value);
lt_list lt_utf16_chars(lt_utf16 value);
lt_list lt_utf32_chars(lt_utf32 value);

/* Equality, ordering, display and boundary validation. */
bool lt_ascii_eq(lt_ascii left, lt_ascii right);
int lt_ascii_cmp(lt_ascii left, lt_ascii right);
bool lt_utf8_eq(lt_utf8 left, lt_utf8 right);
int lt_utf8_cmp(lt_utf8 left, lt_utf8 right);
bool lt_utf16_eq(lt_utf16 left, lt_utf16 right);
int lt_utf16_cmp(lt_utf16 left, lt_utf16 right);
bool lt_utf32_eq(lt_utf32 left, lt_utf32 right);
int lt_utf32_cmp(lt_utf32 left, lt_utf32 right);
lt_str lt_disp_ascii(lt_ascii value);
lt_str lt_disp_utf8(lt_utf8 value);
void lt_buf_ascii(lt_buf *buf, lt_ascii value);
void lt_buf_utf8(lt_buf *buf, lt_utf8 value);
void lt_buf_utf16(lt_buf *buf, lt_utf16 value);
void lt_buf_utf32(lt_buf *buf, lt_utf32 value);
lt_str lt_disp_utf16(lt_utf16 value);
lt_str lt_disp_utf32(lt_utf32 value);
lt_utf8 lt_disp_ascii_utf8(lt_ascii value);
lt_utf8 lt_disp_utf16_utf8(lt_utf16 value);
lt_utf8 lt_disp_utf32_utf8(lt_utf32 value);
void lt_print_ascii(lt_ascii value);
void lt_print_utf8(lt_utf8 value);
void lt_print_utf16(lt_utf16 value);
void lt_print_utf32(lt_utf32 value);
void lt_validate_ascii(lt_ascii value);
void lt_validate_utf8(lt_utf8 value);
void lt_validate_utf16(lt_utf16 value);
void lt_validate_utf32(lt_utf32 value);

/* Boundary conversion (convert mode). */
lt_ascii lt_ascii_boundary(lt_ascii value);
lt_utf8 lt_utf8_boundary(lt_utf8 value);
lt_utf16 lt_utf16_boundary(lt_utf16 value);
lt_utf32 lt_utf32_boundary(lt_utf32 value);

/* Explicit text-to-text conversions. Each returns false on invalid input. */
bool lt_ascii_to_ascii(lt_ascii value, lt_ascii *out);
bool lt_utf8_to_utf8(lt_utf8 value, lt_utf8 *out);
bool lt_utf16_to_utf16(lt_utf16 value, lt_utf16 *out);
bool lt_utf32_to_utf32(lt_utf32 value, lt_utf32 *out);
bool lt_ascii_to_utf8(lt_ascii value, lt_utf8 *out);
bool lt_ascii_to_utf16(lt_ascii value, lt_utf16 *out);
bool lt_ascii_to_utf32(lt_ascii value, lt_utf32 *out);
bool lt_utf8_to_ascii(lt_utf8 value, lt_ascii *out);
bool lt_utf8_to_utf16(lt_utf8 value, lt_utf16 *out);
bool lt_utf8_to_utf32(lt_utf8 value, lt_utf32 *out);
bool lt_utf16_to_ascii(lt_utf16 value, lt_ascii *out);
bool lt_utf16_to_utf8(lt_utf16 value, lt_utf8 *out);
bool lt_utf16_to_utf32(lt_utf16 value, lt_utf32 *out);
bool lt_utf32_to_ascii(lt_utf32 value, lt_ascii *out);
bool lt_utf32_to_utf8(lt_utf32 value, lt_utf8 *out);
bool lt_utf32_to_utf16(lt_utf32 value, lt_utf16 *out);

/* Full text operations on Utf8. */
lt_utf8 lt_utf8_trim(lt_utf8 value);
lt_utf8 lt_utf8_trim_indent(lt_utf8 value);
lt_utf8 lt_utf8_lower(lt_utf8 value);
lt_utf8 lt_utf8_upper(lt_utf8 value);
lt_list lt_utf8_split(lt_utf8 value, lt_utf8 separator);
bool lt_utf8_starts_with(lt_utf8 value, lt_utf8 prefix);
bool lt_utf8_ends_with(lt_utf8 value, lt_utf8 suffix);
bool lt_utf8_contains(lt_utf8 value, lt_utf8 needle);
lt_utf8 lt_utf8_replace(lt_utf8 value, lt_utf8 from, lt_utf8 to);
bool lt_utf8_parse_int(lt_utf8 value, int64_t *out);
lt_utf8 lt_utf8_join(lt_list items, lt_utf8 separator);
bool lt_utf8_parse_decimal(lt_utf8 value, lt_decimal *out);

/* C const char * boundary helpers. They do not carry embedded NUL. */
char *utf8_to_cstr(lt_utf8 value);
lt_utf8 utf8_from_cstr(const char *value);
char *lt_utf8_to_cstr(lt_utf8 value);
lt_utf8 lt_utf8_from_cstr(const char *value);

#endif
