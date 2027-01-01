// Lingua Tungga C runtime (bytes domain).
#ifndef LT_BYTES_H
#define LT_BYTES_H

#include "lt_core.h"

lt_bytes lt_bytes_empty(void);
uint64_t lt_bytes_len(lt_bytes value);
bool lt_bytes_get(lt_bytes value, uint64_t index, int64_t *out);
lt_bytes lt_bytes_slice(lt_bytes value, uint64_t start, uint64_t end);
lt_bytes lt_bytes_concat(lt_bytes left, lt_bytes right);
bool lt_bytes_eq(lt_bytes left, lt_bytes right);
int lt_bytes_cmp(lt_bytes left, lt_bytes right);
lt_utf8 lt_disp_bytes(lt_bytes value);
lt_utf8 lt_hex_encode(lt_bytes value);
bool lt_hex_decode(lt_utf8 value, lt_bytes *out);
lt_utf8 lt_base64_encode(lt_bytes value);
bool lt_base64_decode(lt_utf8 value, lt_bytes *out);

bool lt_ascii_to_bytes(lt_ascii value, lt_bytes *out);
bool lt_utf8_to_bytes(lt_utf8 value, lt_bytes *out);
bool lt_utf16_to_bytes_le(lt_utf16 value, lt_bytes *out);
bool lt_utf16_to_bytes_be(lt_utf16 value, lt_bytes *out);
bool lt_utf32_to_bytes_le(lt_utf32 value, lt_bytes *out);
bool lt_utf32_to_bytes_be(lt_utf32 value, lt_bytes *out);
bool lt_bytes_to_ascii(lt_bytes value, lt_ascii *out);
bool lt_bytes_to_utf8(lt_bytes value, lt_utf8 *out);
bool lt_bytes_to_utf16_le(lt_bytes value, lt_utf16 *out);
bool lt_bytes_to_utf16_be(lt_bytes value, lt_utf16 *out);
bool lt_bytes_to_utf32_le(lt_bytes value, lt_utf32 *out);
bool lt_bytes_to_utf32_be(lt_bytes value, lt_utf32 *out);

#endif
