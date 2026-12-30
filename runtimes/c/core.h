// Lingua Tungga C runtime (core domain).
#ifndef LT_CORE_H
#define LT_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <setjmp.h>

/* --- arena ------------------------------------------------------------- */
/* One arena per thread. Values returned by generated `api` functions stay
 * valid until lt_arena_reset(); call it between independent batches, after
 * every value from the previous batch has been consumed. */
void *lt_alloc(size_t bytes);
void *lt_alloc_zeroed(size_t bytes);
void lt_arena_reset(void);
/* Internal: swap the current thread arena block list, returning the old
 * head pointer. Used by the generated ABI context to own per-call
 * allocations without exposing the arena representation. */
void *lt_arena_exchange(void *blocks);
/* Internal: install a non-local exit target for allocation failure during an
 * ABI call; returns the previous handler. NULL restores abort-on-failure. */
jmp_buf *lt_alloc_set_jmp(jmp_buf *handler);

/* Arena accounting and the exhaustion guard. `lt_alloc` never frees, so a
 * long-lived batch keeps growing: watch `lt_arena_peak()` and reset between
 * batches. A limit of 0 (the default) means "no limit"; a non-zero limit makes
 * `lt_alloc` report the overrun on stderr and abort instead of letting the
 * process be killed by the operating system. `LT_ARENA_LIMIT_BYTES` in the
 * environment seeds the limit once, before the first allocation. */
void lt_arena_set_limit(size_t bytes);
size_t lt_arena_limit(void);
size_t lt_arena_used(void);
size_t lt_arena_peak(void);

/* --- portable multi-limb 128-bit integers ------------------------------ */
#ifndef LT_SHARED_I128
#define LT_SHARED_I128
typedef struct {
    uint64_t lo;
    uint64_t hi;
} lt_i128;
#endif

#ifndef LT_SHARED_U128
#define LT_SHARED_U128
typedef struct {
    uint64_t lo;
    uint64_t hi;
} lt_u128;
#endif

/* --- encoded text types ------------------------------------------------ */
/* Encoded text types are length-prefixed aggregates: U+0000 is data, not a
 * terminator. */
#ifndef LT_SHARED_ASCII
#define LT_SHARED_ASCII
typedef struct {
    const uint8_t *data;
    size_t len;
} lt_ascii;
#endif

#ifndef LT_SHARED_UTF8
#define LT_SHARED_UTF8
typedef struct {
    const uint8_t *data;
    size_t len;
} lt_utf8;
#endif

#ifndef LT_SHARED_UTF16
#define LT_SHARED_UTF16
typedef struct {
    const uint16_t *data;
    size_t len;
} lt_utf16;
#endif

#ifndef LT_SHARED_UTF32
#define LT_SHARED_UTF32
typedef struct {
    const uint32_t *data;
    size_t len;
} lt_utf32;
#endif

/* --- immutable byte sequences ------------------------------------------ */
#ifndef LT_SHARED_BYTES
#define LT_SHARED_BYTES
typedef struct {
    const uint8_t *data;
    size_t len;
} lt_bytes;
#endif

/* --- decimal and JSON number values ------------------------------------ */
/* Value = coefficient x 10^-scale, where the coefficient is a full signed
 * 128-bit two's-complement integer. `lt_decimal_valid` checks the scale; the
 * coefficient field pair can represent every i128 value including MIN. */
#ifndef LT_SHARED_DECIMAL
#define LT_SHARED_DECIMAL
typedef struct {
    uint64_t lo;
    int64_t hi;
    uint8_t scale;
} lt_decimal;
#endif

#ifndef LT_SHARED_NUM_ERROR
#define LT_SHARED_NUM_ERROR
typedef enum {
    LT_NUM_DIVISION_BY_ZERO,
    LT_NUM_OVERFLOW,
    LT_NUM_SCALE_OVERFLOW,
    LT_NUM_NON_TERMINATING
} lt_num_error;
#endif

#ifndef LT_SHARED_ROUNDING
#define LT_SHARED_ROUNDING
typedef enum {
    LT_ROUND_HALF_EVEN,
    LT_ROUND_HALF_UP,
    LT_ROUND_TRUNC,
    LT_ROUND_FLOOR,
    LT_ROUND_CEIL
} lt_rounding;
#endif

#ifndef LT_SHARED_ORDERING
#define LT_SHARED_ORDERING
typedef enum {
    LT_ORDERING_LESS,
    LT_ORDERING_EQUAL,
    LT_ORDERING_GREATER
} lt_ordering;
#endif

#ifndef LT_SHARED_JSON_NUMBER
#define LT_SHARED_JSON_NUMBER
typedef struct {
    const uint8_t *data;
    size_t len;
} lt_json_number;
#endif

/* --- containers -------------------------------------------------------- */
#ifndef LT_SHARED_LIST
#define LT_SHARED_LIST
typedef struct {
    unsigned char *data;
    size_t len;
    size_t cap;
    size_t elem_size;
} lt_list;
#endif

#ifndef LT_SHARED_MAP
#define LT_SHARED_MAP
typedef struct {
    unsigned char *keys;
    unsigned char *vals;
    size_t len;
    size_t ksize;
    size_t vsize;
    bool (*eq)(const void *, const void *);
    int (*cmp)(const void *, const void *);
    /* Spare slots behind `len`, so in-place inserts grow amortized instead of
     * reallocating every entry. */
    size_t cap;
} lt_map;
#endif

#ifndef LT_SHARED_DICT
#define LT_SHARED_DICT
typedef struct {
    lt_utf8 *keys;
    unsigned char *vals;
    size_t len;
    size_t vsize;
    size_t cap;
} lt_dict;
#endif

#ifndef LT_SHARED_SET
#define LT_SHARED_SET
typedef struct {
    unsigned char *data;
    size_t len;
    size_t elem_size;
    int (*cmp)(const void *, const void *);
} lt_set;
#endif

/* --- string builder ---------------------------------------------------- */
typedef struct {
    char *data;
    size_t len;
    size_t cap;
} lt_buf;

lt_buf lt_buf_new(void);
void lt_buf_bytes(lt_buf *buf, const char *data, size_t bytes);
void lt_buf_cstr(lt_buf *buf, const char *value);
void lt_buf_char(lt_buf *buf, uint32_t code_point);
void lt_buf_i64(lt_buf *buf, int64_t value);
void lt_buf_bool(lt_buf *buf, bool value);
void lt_buf_ascii(lt_buf *buf, lt_ascii value);
void lt_buf_utf8(lt_buf *buf, lt_utf8 value);
void lt_buf_utf16(lt_buf *buf, lt_utf16 value);
void lt_buf_utf32(lt_buf *buf, lt_utf32 value);
lt_utf8 lt_buf_finish_utf8(lt_buf *buf);

/* --- control ----------------------------------------------------------- */
void lt_panic(const char *message);

#endif
