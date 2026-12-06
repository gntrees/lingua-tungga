#include "lt_runtime.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* --- arena ------------------------------------------------------------- */

typedef struct LtBlock {
    struct LtBlock *next;
    size_t used;
    size_t cap;
    unsigned char *data;
} LtBlock;

static LtBlock *lt_blocks = NULL;
static int lt_failures = 0;

#if defined(_MSC_VER)
#define LT_THREAD_LOCAL __declspec(thread)
#else
#define LT_THREAD_LOCAL _Thread_local
#endif

/* One arena per thread; api results stay valid until lt_arena_reset(). */
static LT_THREAD_LOCAL LtBlock *lt_thread_blocks = NULL;

void *lt_alloc(size_t bytes) {
    const size_t align = 16;
    bytes = (bytes + align - 1) & ~(align - 1);
    if (bytes == 0) {
        bytes = align;
    }
    LtBlock *block = lt_thread_blocks;
    if (block == NULL || block->cap - block->used < bytes) {
        size_t cap = bytes > 65536 ? bytes : 65536;
        block = (LtBlock *)malloc(sizeof(LtBlock));
        if (block == NULL) {
            abort();
        }
        block->data = (unsigned char *)malloc(cap);
        if (block->data == NULL) {
            abort();
        }
        block->used = 0;
        block->cap = cap;
        block->next = lt_thread_blocks;
        lt_thread_blocks = block;
    }
    void *ptr = block->data + block->used;
    block->used += bytes;
    return ptr;
}

void *lt_alloc_zeroed(size_t bytes) {
    void *ptr = lt_alloc(bytes);
    memset(ptr, 0, bytes);
    return ptr;
}

void lt_arena_reset(void) {
    LtBlock *block = lt_thread_blocks;
    while (block != NULL) {
        LtBlock *next = block->next;
        free(block->data);
        free(block);
        block = next;
    }
    lt_thread_blocks = NULL;
}

/* --- UTF-8 ------------------------------------------------------------- */

static size_t lt_utf8_width(unsigned char lead) {
    if (lead < 0x80) return 1;
    if ((lead & 0xE0) == 0xC0) return 2;
    if ((lead & 0xF0) == 0xE0) return 3;
    if ((lead & 0xF8) == 0xF0) return 4;
    return 1;
}

static size_t lt_utf8_offset(lt_str value, size_t index) {
    size_t offset = 0;
    size_t count = 0;
    while (offset < value.bytes && count < index) {
        offset += lt_utf8_width((unsigned char)value.ptr[offset]);
        count++;
    }
    if (offset > value.bytes) offset = value.bytes;
    return offset;
}

lt_str lt_str_lit(const char *ptr, size_t bytes) {
    lt_str value = {ptr, bytes};
    return value;
}

lt_str lt_str_cstr(const char *ptr) {
    lt_str value = {ptr, ptr == NULL ? 0 : strlen(ptr)};
    return value;
}

size_t lt_str_len(lt_str value) {
    size_t count = 0;
    size_t offset = 0;
    while (offset < value.bytes) {
        offset += lt_utf8_width((unsigned char)value.ptr[offset]);
        count++;
    }
    return count;
}

lt_str lt_str_slice(lt_str value, int64_t start, int64_t end) {
    int64_t chars = (int64_t)lt_str_len(value);
    if (start < 0) start = 0;
    if (end > chars) end = chars;
    if (start > end) start = end;
    size_t from = lt_utf8_offset(value, (size_t)start);
    size_t to = lt_utf8_offset(value, (size_t)end);
    lt_str out = {value.ptr + from, to - from};
    return out;
}

int lt_str_cmp(lt_str left, lt_str right) {
    size_t limit = left.bytes < right.bytes ? left.bytes : right.bytes;
    int step = memcmp(left.ptr, right.ptr, limit);
    if (step != 0) return step < 0 ? -1 : 1;
    if (left.bytes == right.bytes) return 0;
    return left.bytes < right.bytes ? -1 : 1;
}

bool lt_str_eq(lt_str left, lt_str right) {
    return left.bytes == right.bytes && memcmp(left.ptr, right.ptr, left.bytes) == 0;
}

lt_str lt_str_concat(lt_str left, lt_str right) {
    char *data = (char *)lt_alloc(left.bytes + right.bytes + 1);
    memcpy(data, left.ptr, left.bytes);
    memcpy(data + left.bytes, right.ptr, right.bytes);
    data[left.bytes + right.bytes] = '\0';
    lt_str out = {data, left.bytes + right.bytes};
    return out;
}

lt_str lt_str_from_buf(char *ptr, size_t bytes) {
    lt_str out = {ptr, bytes};
    return out;
}

/* --- builder ----------------------------------------------------------- */

lt_buf lt_buf_new(void) {
    lt_buf buf = {NULL, 0, 0};
    return buf;
}

static void lt_buf_reserve(lt_buf *buf, size_t extra) {
    if (buf->len + extra + 1 <= buf->cap) return;
    size_t cap = buf->cap == 0 ? 64 : buf->cap;
    while (cap < buf->len + extra + 1) cap *= 2;
    char *data = (char *)lt_alloc(cap);
    if (buf->data != NULL) {
        memcpy(data, buf->data, buf->len);
    }
    buf->data = data;
    buf->cap = cap;
}

void lt_buf_str(lt_buf *buf, lt_str value) {
    lt_buf_reserve(buf, value.bytes);
    memcpy(buf->data + buf->len, value.ptr, value.bytes);
    buf->len += value.bytes;
    buf->data[buf->len] = '\0';
}

void lt_buf_cstr(lt_buf *buf, const char *value) {
    lt_buf_str(buf, lt_str_cstr(value));
}

void lt_buf_char(lt_buf *buf, uint32_t code_point) {
    char bytes[4];
    size_t count;
    if (code_point < 0x80) {
        bytes[0] = (char)code_point;
        count = 1;
    } else if (code_point < 0x800) {
        bytes[0] = (char)(0xC0 | (code_point >> 6));
        bytes[1] = (char)(0x80 | (code_point & 0x3F));
        count = 2;
    } else if (code_point < 0x10000) {
        bytes[0] = (char)(0xE0 | (code_point >> 12));
        bytes[1] = (char)(0x80 | ((code_point >> 6) & 0x3F));
        bytes[2] = (char)(0x80 | (code_point & 0x3F));
        count = 3;
    } else {
        bytes[0] = (char)(0xF0 | (code_point >> 18));
        bytes[1] = (char)(0x80 | ((code_point >> 12) & 0x3F));
        bytes[2] = (char)(0x80 | ((code_point >> 6) & 0x3F));
        bytes[3] = (char)(0x80 | (code_point & 0x3F));
        count = 4;
    }
    lt_buf_reserve(buf, count);
    memcpy(buf->data + buf->len, bytes, count);
    buf->len += count;
    buf->data[buf->len] = '\0';
}

void lt_buf_i64(lt_buf *buf, int64_t value) {
    char text[32];
    snprintf(text, sizeof(text), "%lld", (long long)value);
    lt_buf_cstr(buf, text);
}

void lt_buf_f64(lt_buf *buf, double value) {
    lt_buf_str(buf, lt_disp_f64(value));
}

void lt_buf_bool(lt_buf *buf, bool value) {
    lt_buf_cstr(buf, value ? "true" : "false");
}

lt_str lt_buf_finish(lt_buf *buf) {
    lt_buf_reserve(buf, 0);
    buf->data[buf->len] = '\0';
    lt_str out = {buf->data, buf->len};
    return out;
}

/* --- display ----------------------------------------------------------- */

lt_str lt_disp_i64(int64_t value) {
    char text[32];
    snprintf(text, sizeof(text), "%lld", (long long)value);
    size_t len = strlen(text);
    char *data = (char *)lt_alloc(len + 1);
    memcpy(data, text, len + 1);
    lt_str out = {data, len};
    return out;
}

lt_str lt_disp_f64(double value) {
    char text[64];
    if (isnan(value)) {
        return lt_str_cstr("NaN");
    }
    if (isinf(value)) {
        return lt_str_cstr(value > 0 ? "Infinity" : "-Infinity");
    }
    if (value == trunc(value)) {
        snprintf(text, sizeof(text), "%.1f", value);
    } else {
        snprintf(text, sizeof(text), "%.17g", value);
    }
    size_t len = strlen(text);
    char *data = (char *)lt_alloc(len + 1);
    memcpy(data, text, len + 1);
    lt_str out = {data, len};
    return out;
}

lt_str lt_disp_bool(bool value) {
    return lt_str_cstr(value ? "true" : "false");
}

lt_str lt_disp_str(lt_str value) {
    return value;
}

lt_str lt_disp_unit(void) {
    return lt_str_cstr("()");
}

/* --- Int --------------------------------------------------------------- */

int64_t lt_iadd(int64_t a, int64_t b) {
    return (int64_t)((uint64_t)a + (uint64_t)b);
}

int64_t lt_isub(int64_t a, int64_t b) {
    return (int64_t)((uint64_t)a - (uint64_t)b);
}

int64_t lt_imul(int64_t a, int64_t b) {
    return (int64_t)((uint64_t)a * (uint64_t)b);
}

int64_t lt_idiv(int64_t a, int64_t b) {
    if (b == 0) return 0;
    if (a == INT64_MIN && b == -1) return INT64_MIN;
    return a / b;
}

int64_t lt_irem(int64_t a, int64_t b) {
    if (b == 0) return 0;
    if (a == INT64_MIN && b == -1) return 0;
    return a % b;
}

int64_t lt_ineg(int64_t value) {
    return (int64_t)(0 - (uint64_t)value);
}

/* --- Float ------------------------------------------------------------- */

double lt_fdiv(double a, double b) {
    return a / b;
}

double lt_frem(double a, double b) {
    return fmod(a, b);
}

bool lt_feq(double a, double b) {
    return a == b;
}

/* --- math -------------------------------------------------------------- */

double lt_math_abs(double value) { return fabs(value); }
double lt_math_floor(double value) { return floor(value); }
double lt_math_ceil(double value) { return ceil(value); }
double lt_math_round(double value) { return round(value); }
double lt_math_sqrt(double value) { return sqrt(value); }
double lt_math_pow(double base, double exponent) { return pow(base, exponent); }
double lt_math_min(double a, double b) { return a < b ? a : b; }
double lt_math_max(double a, double b) { return a > b ? a : b; }
double lt_math_pi(void) { return 3.14159265358979323846; }

/* --- Str stdlib -------------------------------------------------------- */

lt_str lt_str_trim(lt_str value) {
    size_t start = 0;
    size_t end = value.bytes;
    while (start < end && (unsigned char)value.ptr[start] <= ' ') start++;
    while (end > start && (unsigned char)value.ptr[end - 1] <= ' ') end--;
    lt_str out = {value.ptr + start, end - start};
    return out;
}

lt_str lt_str_lower(lt_str value) {
    char *data = (char *)lt_alloc(value.bytes + 1);
    for (size_t index = 0; index < value.bytes; index++) {
        unsigned char byte = (unsigned char)value.ptr[index];
        data[index] = (byte >= 'A' && byte <= 'Z') ? (char)(byte + 32) : (char)byte;
    }
    data[value.bytes] = '\0';
    lt_str out = {data, value.bytes};
    return out;
}

lt_str lt_str_upper(lt_str value) {
    char *data = (char *)lt_alloc(value.bytes + 1);
    for (size_t index = 0; index < value.bytes; index++) {
        unsigned char byte = (unsigned char)value.ptr[index];
        data[index] = (byte >= 'a' && byte <= 'z') ? (char)(byte - 32) : (char)byte;
    }
    data[value.bytes] = '\0';
    lt_str out = {data, value.bytes};
    return out;
}

bool lt_str_starts_with(lt_str value, lt_str prefix) {
    return value.bytes >= prefix.bytes &&
           memcmp(value.ptr, prefix.ptr, prefix.bytes) == 0;
}

bool lt_str_ends_with(lt_str value, lt_str suffix) {
    return value.bytes >= suffix.bytes &&
           memcmp(value.ptr + value.bytes - suffix.bytes, suffix.ptr, suffix.bytes) == 0;
}

bool lt_str_contains(lt_str value, lt_str needle) {
    if (needle.bytes == 0) return true;
    if (value.bytes < needle.bytes) return false;
    for (size_t index = 0; index + needle.bytes <= value.bytes; index++) {
        if (memcmp(value.ptr + index, needle.ptr, needle.bytes) == 0) return true;
    }
    return false;
}

lt_str lt_str_replace(lt_str value, lt_str from, lt_str to) {
    if (from.bytes == 0) return value;
    lt_buf out = lt_buf_new();
    size_t index = 0;
    while (index < value.bytes) {
        if (index + from.bytes <= value.bytes &&
            memcmp(value.ptr + index, from.ptr, from.bytes) == 0) {
            lt_buf_str(&out, to);
            index += from.bytes;
        } else {
            lt_buf_char(&out, (unsigned char)value.ptr[index]);
            index++;
        }
    }
    return lt_buf_finish(&out);
}

/* --- tests ------------------------------------------------------------- */

static void lt_fail(const char *where) {
    lt_failures++;
    fprintf(stderr, "FAIL %s\n", where);
}

void lt_expect_eq_i64(int64_t left, int64_t right, const char *where) {
    if (left != right) {
        lt_failures++;
        fprintf(stderr, "FAIL %s: %lld != %lld\n", where, (long long)left, (long long)right);
    }
}

void lt_expect_ne_i64(int64_t left, int64_t right, const char *where) {
    if (left == right) lt_fail(where);
}

void lt_expect_eq_f64(double left, double right, const char *where) {
    if (!(left == right)) {
        lt_failures++;
        fprintf(stderr, "FAIL %s: %g != %g\n", where, left, right);
    }
}

void lt_expect_ne_f64(double left, double right, const char *where) {
    if (left == right) lt_fail(where);
}

void lt_expect_eq_str(lt_str left, lt_str right, const char *where) {
    if (!lt_str_eq(left, right)) {
        lt_failures++;
        fprintf(stderr, "FAIL %s: %.*s != %.*s\n", where, (int)left.bytes, left.ptr,
                (int)right.bytes, right.ptr);
    }
}

void lt_expect_ne_str(lt_str left, lt_str right, const char *where) {
    if (lt_str_eq(left, right)) lt_fail(where);
}

void lt_expect_eq_bool(bool left, bool right, const char *where) {
    if (left != right) lt_fail(where);
}

void lt_expect_ne_bool(bool left, bool right, const char *where) {
    if (left == right) lt_fail(where);
}

void lt_expect_true(bool value, const char *where) {
    if (!value) lt_fail(where);
}

void lt_expect_false(bool value, const char *where) {
    if (value) lt_fail(where);
}

int lt_test_failures(void) {
    return lt_failures;
}
