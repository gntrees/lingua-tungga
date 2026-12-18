// Lingua Tungga C runtime (bytes domain).
#ifndef LT_BYTES_H
#define LT_BYTES_H

#include "lt_core.h"

/* --- immutable byte sequences ------------------------------------------ */
typedef struct {
    const uint8_t *data;
    size_t len;
} lt_bytes;

lt_bytes lt_bytes_empty(void);
lt_bytes lt_bytes_from_str(lt_str value);
lt_str lt_bytes_to_str(lt_bytes value);
int64_t lt_bytes_len(lt_bytes value);
bool lt_bytes_get(lt_bytes value, int64_t index, int64_t *out);
lt_bytes lt_bytes_slice(lt_bytes value, int64_t start, int64_t end);
lt_bytes lt_bytes_concat(lt_bytes left, lt_bytes right);
bool lt_bytes_eq(lt_bytes left, lt_bytes right);
int lt_bytes_cmp(lt_bytes left, lt_bytes right);
lt_str lt_disp_bytes(lt_bytes value);

#endif
