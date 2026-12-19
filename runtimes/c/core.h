// Lingua Tungga C runtime (core domain).
#ifndef LT_CORE_H
#define LT_CORE_H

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

/* --- portable multi-limb 128-bit integers ------------------------------ */
typedef struct {
    uint64_t lo;
    uint64_t hi;
} lt_i128;

typedef struct {
    uint64_t lo;
    uint64_t hi;
} lt_u128;

/* --- strings ----------------------------------------------------------- */
/* Str is a UTF-8, NUL-terminated `const char *`. */
typedef const char *lt_str;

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

/* --- control ----------------------------------------------------------- */
void lt_panic(const char *message);

#endif
