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
    // A negative index counts from the end, as the managed targets do.
    if (start < 0) start += chars;
    if (end < 0) end += chars;
    if (start < 0) start = 0;
    if (end > chars) end = chars;
    if (end < 0) end = 0;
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
        // Shortest decimal that parses back to the same double, matching the
        // other targets' display (printf's %.17g keeps a spurious last digit).
        for (int precision = 1; precision <= 17; precision++) {
            snprintf(text, sizeof(text), "%.*g", precision, value);
            if (strtod(text, NULL) == value) break;
        }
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

void lt_print(lt_str text) {
    if (text.bytes > 0) {
        fwrite(text.ptr, 1, text.bytes, stdout);
    }
    fputc('\n', stdout);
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

/* --- control ----------------------------------------------------------- */

void lt_panic(const char *message) {
    fprintf(stderr, "%s\n", message != NULL ? message : "error");
    exit(1);
}

static void lt_copy_bytes(void *dst, const void *src, size_t bytes) {
    if (bytes != 0) memcpy(dst, src, bytes);
}

/* --- immutable lists --------------------------------------------------- */

lt_list lt_list_new(size_t elem_size) {
    lt_list list = {NULL, 0, 0, elem_size};
    return list;
}

static size_t lt_list_next_cap(size_t cap, size_t need) {
    size_t next = cap != 0 ? cap : 4;
    while (next < need) {
        if (next > ((size_t)-1) / 2) {
            next = need;
            break;
        }
        next *= 2;
    }
    return next;
}

lt_list lt_list_push(lt_list list, const void *elem) {
    size_t es = list.elem_size;
    size_t new_len = list.len + 1;
    size_t cap = lt_list_next_cap(list.cap, new_len);
    unsigned char *data = (unsigned char *)lt_alloc(cap * es);
    lt_copy_bytes(data, list.data, list.len * es);
    lt_copy_bytes(data + list.len * es, elem, es);
    lt_list out = {data, new_len, cap, es};
    return out;
}

void *lt_list_at(lt_list *list, size_t index) {
    if (list == NULL || index >= list->len) return NULL;
    return list->data + index * list->elem_size;
}

size_t lt_list_len(const lt_list *list) {
    return list == NULL ? 0 : list->len;
}

lt_list lt_list_copy(lt_list list) {
    lt_list out = list;
    out.data = (unsigned char *)lt_alloc(list.len * list.elem_size);
    lt_copy_bytes(out.data, list.data, list.len * list.elem_size);
    out.cap = list.len;
    return out;
}

lt_list lt_list_sort(lt_list list, int (*cmp)(const void *, const void *)) {
    lt_list out = lt_list_copy(list);
    size_t n = out.len;
    if (n < 2 || cmp == NULL) return out;
    size_t es = out.elem_size;
    unsigned char *tmp = (unsigned char *)lt_alloc(n * es);
    unsigned char *src = out.data;
    unsigned char *dst = tmp;
    for (size_t width = 1; width < n;) {
        size_t step = 2 * width;
        for (size_t base = 0; base < n; base += step) {
            size_t mid = base + width < n ? base + width : n;
            size_t end = base + step < n ? base + step : n;
            size_t left = base, right = mid, pos = base;
            while (left < mid && right < end) {
                if (cmp(src + left * es, src + right * es) <= 0) {
                    lt_copy_bytes(dst + pos * es, src + left * es, es);
                    left++;
                } else {
                    lt_copy_bytes(dst + pos * es, src + right * es, es);
                    right++;
                }
                pos++;
            }
            while (left < mid) {
                lt_copy_bytes(dst + pos * es, src + left * es, es);
                left++;
                pos++;
            }
            while (right < end) {
                lt_copy_bytes(dst + pos * es, src + right * es, es);
                right++;
                pos++;
            }
        }
        {
            unsigned char *swap = src;
            src = dst;
            dst = swap;
        }
        if (width > n / 2) break;
        width *= 2;
    }
    if (src != out.data) lt_copy_bytes(out.data, src, n * es);
    return out;
}

lt_list lt_list_reverse(lt_list list) {
    lt_list out = list;
    size_t es = list.elem_size;
    out.data = (unsigned char *)lt_alloc(list.len * es);
    for (size_t i = 0; i < list.len; i++) {
        lt_copy_bytes(out.data + i * es, list.data + (list.len - 1 - i) * es, es);
    }
    out.cap = list.len;
    return out;
}

lt_list lt_list_concat(lt_list a, lt_list b) {
    size_t es = a.elem_size;
    lt_list out = a;
    out.data = (unsigned char *)lt_alloc((a.len + b.len) * es);
    lt_copy_bytes(out.data, a.data, a.len * es);
    lt_copy_bytes(out.data + a.len * es, b.data, b.len * es);
    out.len = a.len + b.len;
    out.cap = out.len;
    return out;
}

bool lt_list_eq(lt_list a, lt_list b, size_t elem_size,
                bool (*eq)(const void *, const void *)) {
    if (a.len != b.len) return false;
    if (elem_size == 0) return true;
    for (size_t i = 0; i < a.len; i++) {
        const void *x = a.data + i * elem_size;
        const void *y = b.data + i * elem_size;
        if (eq != NULL) {
            if (!eq(x, y)) return false;
        } else if (memcmp(x, y, elem_size) != 0) {
            return false;
        }
    }
    return true;
}

lt_str lt_list_disp(lt_list *list, lt_str (*disp)(const void *)) {
    lt_buf buf = lt_buf_new();
    lt_buf_cstr(&buf, "List(");
    if (list != NULL) {
        for (size_t i = 0; i < list->len; i++) {
            if (i != 0) lt_buf_cstr(&buf, ", ");
            lt_buf_str(&buf, disp(list->data + i * list->elem_size));
        }
    }
    lt_buf_cstr(&buf, ")");
    return lt_buf_finish(&buf);
}

/* --- immutable maps ---------------------------------------------------- */

lt_map lt_map_new(size_t ksize, size_t vsize,
                  bool (*eq)(const void *, const void *),
                  int (*cmp)(const void *, const void *)) {
    lt_map map = {NULL, NULL, 0, ksize, vsize, eq, cmp};
    return map;
}

static bool lt_map_lookup(const lt_map *map, const void *key, size_t *index) {
    if (map->cmp != NULL) {
        size_t lo = 0, hi = map->len;
        while (lo < hi) {
            size_t mid = lo + (hi - lo) / 2;
            int order = map->cmp(map->keys + mid * map->ksize, key);
            if (order == 0) {
                *index = mid;
                return true;
            }
            if (order < 0) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        return false;
    }
    for (size_t i = 0; i < map->len; i++) {
        if (map->eq(map->keys + i * map->ksize, key)) {
            *index = i;
            return true;
        }
    }
    return false;
}

static size_t lt_map_position(const lt_map *map, const void *key) {
    if (map->cmp == NULL) return map->len;
    size_t lo = 0, hi = map->len;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        if (map->cmp(map->keys + mid * map->ksize, key) < 0) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    return lo;
}

lt_map lt_map_insert(lt_map map, const void *key, const void *value) {
    size_t ks = map.ksize, vs = map.vsize;
    size_t index = 0;
    if (lt_map_lookup(&map, key, &index)) {
        unsigned char *vals = (unsigned char *)lt_alloc(map.len * vs);
        lt_copy_bytes(vals, map.vals, map.len * vs);
        lt_copy_bytes(vals + index * vs, value, vs);
        map.vals = vals;
        return map;
    }
    size_t pos = lt_map_position(&map, key);
    size_t new_len = map.len + 1;
    unsigned char *keys = (unsigned char *)lt_alloc(new_len * ks);
    unsigned char *vals = (unsigned char *)lt_alloc(new_len * vs);
    lt_copy_bytes(keys, map.keys, pos * ks);
    lt_copy_bytes(keys + pos * ks, key, ks);
    lt_copy_bytes(keys + (pos + 1) * ks, map.keys + pos * ks, (map.len - pos) * ks);
    lt_copy_bytes(vals, map.vals, pos * vs);
    lt_copy_bytes(vals + pos * vs, value, vs);
    lt_copy_bytes(vals + (pos + 1) * vs, map.vals + pos * vs, (map.len - pos) * vs);
    map.keys = keys;
    map.vals = vals;
    map.len = new_len;
    return map;
}

lt_map lt_map_remove(lt_map map, const void *key) {
    size_t index = 0;
    if (!lt_map_lookup(&map, key, &index)) return map;
    size_t ks = map.ksize, vs = map.vsize;
    size_t new_len = map.len - 1;
    if (new_len == 0) {
        map.keys = NULL;
        map.vals = NULL;
        map.len = 0;
        return map;
    }
    unsigned char *keys = (unsigned char *)lt_alloc(new_len * ks);
    unsigned char *vals = (unsigned char *)lt_alloc(new_len * vs);
    lt_copy_bytes(keys, map.keys, index * ks);
    lt_copy_bytes(keys + index * ks, map.keys + (index + 1) * ks,
                  (new_len - index) * ks);
    lt_copy_bytes(vals, map.vals, index * vs);
    lt_copy_bytes(vals + index * vs, map.vals + (index + 1) * vs,
                  (new_len - index) * vs);
    map.keys = keys;
    map.vals = vals;
    map.len = new_len;
    return map;
}

void *lt_map_get(lt_map *map, const void *key) {
    size_t index = 0;
    if (map == NULL || !lt_map_lookup(map, key, &index)) return NULL;
    return map->vals + index * map->vsize;
}

size_t lt_map_len(const lt_map *map) {
    return map == NULL ? 0 : map->len;
}

lt_list lt_map_keys(lt_map *map) {
    lt_list list = lt_list_new(map->ksize);
    list.data = (unsigned char *)lt_alloc(map->len * map->ksize);
    lt_copy_bytes(list.data, map->keys, map->len * map->ksize);
    list.len = list.cap = map->len;
    return list;
}

lt_list lt_map_values(lt_map *map) {
    lt_list list = lt_list_new(map->vsize);
    list.data = (unsigned char *)lt_alloc(map->len * map->vsize);
    lt_copy_bytes(list.data, map->vals, map->len * map->vsize);
    list.len = list.cap = map->len;
    return list;
}

bool lt_map_eq(lt_map *a, lt_map *b, bool (*value_eq)(const void *, const void *)) {
    if (a->len != b->len) return false;
    for (size_t i = 0; i < a->len; i++) {
        const void *key = a->keys + i * a->ksize;
        size_t index = 0;
        if (!lt_map_lookup(b, key, &index)) return false;
        const void *left = a->vals + i * a->vsize;
        const void *right = b->vals + index * b->vsize;
        if (value_eq != NULL) {
            if (!value_eq(left, right)) return false;
        } else if (a->vsize != 0 && memcmp(left, right, a->vsize) != 0) {
            return false;
        }
    }
    return true;
}

lt_str lt_map_disp(lt_map *map, lt_str (*key_disp)(const void *),
                   lt_str (*value_disp)(const void *)) {
    lt_buf buf = lt_buf_new();
    lt_buf_cstr(&buf, "Map(");
    for (size_t i = 0; i < map->len; i++) {
        if (i != 0) lt_buf_cstr(&buf, ", ");
        lt_buf_str(&buf, key_disp(map->keys + i * map->ksize));
        lt_buf_cstr(&buf, ": ");
        lt_buf_str(&buf, value_disp(map->vals + i * map->vsize));
    }
    lt_buf_cstr(&buf, ")");
    return lt_buf_finish(&buf);
}

/* --- immutable dicts --------------------------------------------------- */

lt_dict lt_dict_new(size_t vsize) {
    lt_dict dict = {NULL, NULL, 0, vsize};
    return dict;
}

static bool lt_dict_lookup(const lt_dict *dict, lt_str key, size_t *index) {
    for (size_t i = 0; i < dict->len; i++) {
        if (lt_str_eq(dict->keys[i], key)) {
            *index = i;
            return true;
        }
    }
    return false;
}

lt_dict lt_dict_insert(lt_dict dict, lt_str key, const void *value) {
    size_t vs = dict.vsize;
    size_t index = 0;
    if (lt_dict_lookup(&dict, key, &index)) {
        unsigned char *vals = (unsigned char *)lt_alloc(dict.len * vs);
        lt_copy_bytes(vals, dict.vals, dict.len * vs);
        lt_copy_bytes(vals + index * vs, value, vs);
        dict.vals = vals;
        return dict;
    }
    size_t new_len = dict.len + 1;
    lt_str *keys = (lt_str *)lt_alloc(new_len * sizeof(lt_str));
    unsigned char *vals = (unsigned char *)lt_alloc(new_len * vs);
    lt_copy_bytes(keys, dict.keys, dict.len * sizeof(lt_str));
    lt_copy_bytes(vals, dict.vals, dict.len * vs);
    keys[dict.len] = key;
    lt_copy_bytes(vals + dict.len * vs, value, vs);
    dict.keys = keys;
    dict.vals = vals;
    dict.len = new_len;
    return dict;
}

lt_dict lt_dict_remove(lt_dict dict, lt_str key) {
    size_t index = 0;
    if (!lt_dict_lookup(&dict, key, &index)) return dict;
    size_t vs = dict.vsize;
    size_t new_len = dict.len - 1;
    if (new_len == 0) {
        dict.keys = NULL;
        dict.vals = NULL;
        dict.len = 0;
        return dict;
    }
    lt_str *keys = (lt_str *)lt_alloc(new_len * sizeof(lt_str));
    unsigned char *vals = (unsigned char *)lt_alloc(new_len * vs);
    lt_copy_bytes(keys, dict.keys, index * sizeof(lt_str));
    lt_copy_bytes(keys + index, dict.keys + index + 1,
                  (new_len - index) * sizeof(lt_str));
    lt_copy_bytes(vals, dict.vals, index * vs);
    lt_copy_bytes(vals + index * vs, dict.vals + (index + 1) * vs,
                  (new_len - index) * vs);
    dict.keys = keys;
    dict.vals = vals;
    dict.len = new_len;
    return dict;
}

void *lt_dict_get(lt_dict *dict, lt_str key) {
    size_t index = 0;
    if (dict == NULL || !lt_dict_lookup(dict, key, &index)) return NULL;
    return dict->vals + index * dict->vsize;
}

size_t lt_dict_len(const lt_dict *dict) {
    return dict == NULL ? 0 : dict->len;
}

lt_list lt_dict_keys(lt_dict *dict) {
    lt_list list = lt_list_new(sizeof(lt_str));
    list.data = (unsigned char *)lt_alloc(dict->len * sizeof(lt_str));
    lt_copy_bytes(list.data, dict->keys, dict->len * sizeof(lt_str));
    list.len = list.cap = dict->len;
    return list;
}

lt_list lt_dict_values(lt_dict *dict) {
    lt_list list = lt_list_new(dict->vsize);
    list.data = (unsigned char *)lt_alloc(dict->len * dict->vsize);
    lt_copy_bytes(list.data, dict->vals, dict->len * dict->vsize);
    list.len = list.cap = dict->len;
    return list;
}

bool lt_dict_eq(lt_dict *a, lt_dict *b,
                bool (*value_eq)(const void *, const void *)) {
    if (a->len != b->len) return false;
    for (size_t i = 0; i < a->len; i++) {
        size_t index = 0;
        if (!lt_dict_lookup(b, a->keys[i], &index)) return false;
        const void *left = a->vals + i * a->vsize;
        const void *right = b->vals + index * b->vsize;
        if (value_eq != NULL) {
            if (!value_eq(left, right)) return false;
        } else if (a->vsize != 0 && memcmp(left, right, a->vsize) != 0) {
            return false;
        }
    }
    return true;
}

lt_str lt_dict_disp(lt_dict *dict, lt_str (*value_disp)(const void *)) {
    lt_buf buf = lt_buf_new();
    lt_buf_cstr(&buf, "Dict(");
    for (size_t i = 0; i < dict->len; i++) {
        if (i != 0) lt_buf_cstr(&buf, ", ");
        lt_buf_str(&buf, dict->keys[i]);
        lt_buf_cstr(&buf, ": ");
        lt_buf_str(&buf, value_disp(dict->vals + i * dict->vsize));
    }
    lt_buf_cstr(&buf, ")");
    return lt_buf_finish(&buf);
}

/* --- immutable sets ---------------------------------------------------- */

lt_set lt_set_new(size_t elem_size, int (*cmp)(const void *, const void *)) {
    lt_set set = {NULL, 0, elem_size, cmp};
    return set;
}

static bool lt_set_lookup(const lt_set *set, const void *elem, size_t *index) {
    if (set->cmp != NULL) {
        size_t lo = 0, hi = set->len;
        while (lo < hi) {
            size_t mid = lo + (hi - lo) / 2;
            int order = set->cmp(set->data + mid * set->elem_size, elem);
            if (order == 0) {
                *index = mid;
                return true;
            }
            if (order < 0) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        return false;
    }
    for (size_t i = 0; i < set->len; i++) {
        if (memcmp(set->data + i * set->elem_size, elem, set->elem_size) == 0) {
            *index = i;
            return true;
        }
    }
    return false;
}

static size_t lt_set_position(const lt_set *set, const void *elem) {
    if (set->cmp == NULL) return set->len;
    size_t lo = 0, hi = set->len;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        if (set->cmp(set->data + mid * set->elem_size, elem) < 0) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    return lo;
}

lt_set lt_set_insert(lt_set set, const void *elem) {
    size_t index = 0;
    if (lt_set_lookup(&set, elem, &index)) return set;
    size_t es = set.elem_size;
    size_t pos = lt_set_position(&set, elem);
    size_t new_len = set.len + 1;
    unsigned char *data = (unsigned char *)lt_alloc(new_len * es);
    lt_copy_bytes(data, set.data, pos * es);
    lt_copy_bytes(data + pos * es, elem, es);
    lt_copy_bytes(data + (pos + 1) * es, set.data + pos * es, (set.len - pos) * es);
    set.data = data;
    set.len = new_len;
    return set;
}

lt_set lt_set_remove(lt_set set, const void *elem) {
    size_t index = 0;
    if (!lt_set_lookup(&set, elem, &index)) return set;
    size_t es = set.elem_size;
    size_t new_len = set.len - 1;
    if (new_len == 0) {
        set.data = NULL;
        set.len = 0;
        return set;
    }
    unsigned char *data = (unsigned char *)lt_alloc(new_len * es);
    lt_copy_bytes(data, set.data, index * es);
    lt_copy_bytes(data + index * es, set.data + (index + 1) * es,
                  (new_len - index) * es);
    set.data = data;
    set.len = new_len;
    return set;
}

bool lt_set_contains(lt_set *set, const void *elem) {
    size_t index = 0;
    return set != NULL && lt_set_lookup(set, elem, &index);
}

size_t lt_set_len(const lt_set *set) {
    return set == NULL ? 0 : set->len;
}

lt_list lt_set_items(lt_set *set) {
    lt_list list = lt_list_new(set->elem_size);
    list.data = (unsigned char *)lt_alloc(set->len * set->elem_size);
    lt_copy_bytes(list.data, set->data, set->len * set->elem_size);
    list.len = list.cap = set->len;
    return list;
}

static lt_set lt_set_clone(lt_set set) {
    lt_set out = set;
    out.data = (unsigned char *)lt_alloc(set.len * set.elem_size);
    lt_copy_bytes(out.data, set.data, set.len * set.elem_size);
    out.len = set.len;
    return out;
}

lt_set lt_set_union(lt_set a, lt_set b) {
    size_t es = a.elem_size;
    if (a.cmp == NULL || b.cmp == NULL) {
        lt_set out = lt_set_clone(a);
        for (size_t i = 0; i < b.len; i++) {
            out = lt_set_insert(out, b.data + i * es);
        }
        return out;
    }
    size_t limit = a.len + b.len;
    unsigned char *data = (unsigned char *)lt_alloc(limit * es);
    size_t i = 0, j = 0, n = 0;
    while (i < a.len && j < b.len) {
        int order = a.cmp(a.data + i * es, b.data + j * es);
        if (order < 0) {
            lt_copy_bytes(data + n * es, a.data + i * es, es);
            i++;
        } else if (order > 0) {
            lt_copy_bytes(data + n * es, b.data + j * es, es);
            j++;
        } else {
            lt_copy_bytes(data + n * es, a.data + i * es, es);
            i++;
            j++;
        }
        n++;
    }
    while (i < a.len) {
        lt_copy_bytes(data + n * es, a.data + i * es, es);
        i++;
        n++;
    }
    while (j < b.len) {
        lt_copy_bytes(data + n * es, b.data + j * es, es);
        j++;
        n++;
    }
    lt_set out = a;
    out.data = data;
    out.len = n;
    return out;
}

lt_set lt_set_intersect(lt_set a, lt_set b) {
    size_t es = a.elem_size;
    unsigned char *data = (unsigned char *)lt_alloc(a.len * es);
    size_t n = 0;
    if (a.cmp == NULL || b.cmp == NULL) {
        for (size_t i = 0; i < a.len; i++) {
            if (lt_set_contains(&b, a.data + i * es)) {
                lt_copy_bytes(data + n * es, a.data + i * es, es);
                n++;
            }
        }
    } else {
        size_t i = 0, j = 0;
        while (i < a.len && j < b.len) {
            int order = a.cmp(a.data + i * es, b.data + j * es);
            if (order < 0) {
                i++;
            } else if (order > 0) {
                j++;
            } else {
                lt_copy_bytes(data + n * es, a.data + i * es, es);
                n++;
                i++;
                j++;
            }
        }
    }
    lt_set out = a;
    out.data = data;
    out.len = n;
    return out;
}

lt_set lt_set_difference(lt_set a, lt_set b) {
    size_t es = a.elem_size;
    unsigned char *data = (unsigned char *)lt_alloc(a.len * es);
    size_t n = 0;
    if (a.cmp == NULL || b.cmp == NULL) {
        for (size_t i = 0; i < a.len; i++) {
            if (!lt_set_contains(&b, a.data + i * es)) {
                lt_copy_bytes(data + n * es, a.data + i * es, es);
                n++;
            }
        }
    } else {
        size_t i = 0, j = 0;
        while (i < a.len) {
            while (j < b.len && a.cmp(b.data + j * es, a.data + i * es) < 0) j++;
            if (j < b.len && a.cmp(a.data + i * es, b.data + j * es) == 0) {
                i++;
                continue;
            }
            lt_copy_bytes(data + n * es, a.data + i * es, es);
            n++;
            i++;
        }
    }
    lt_set out = a;
    out.data = data;
    out.len = n;
    return out;
}

bool lt_set_eq(lt_set *a, lt_set *b) {
    if (a->len != b->len) return false;
    for (size_t i = 0; i < a->len; i++) {
        if (!lt_set_contains(b, a->data + i * a->elem_size)) return false;
    }
    return true;
}

lt_str lt_set_disp(lt_set *set, lt_str (*elem_disp)(const void *)) {
    lt_buf buf = lt_buf_new();
    lt_buf_cstr(&buf, "Set(");
    for (size_t i = 0; i < set->len; i++) {
        if (i != 0) lt_buf_cstr(&buf, ", ");
        lt_buf_str(&buf, elem_disp(set->data + i * set->elem_size));
    }
    lt_buf_cstr(&buf, ")");
    return lt_buf_finish(&buf);
}

/* --- string helpers ---------------------------------------------------- */

static bool lt_ascii_space(unsigned char c) {
    return c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\v' || c == '\f';
}

static bool lt_line_blank(const char *ptr, size_t bytes) {
    for (size_t i = 0; i < bytes; i++) {
        if (!lt_ascii_space((unsigned char)ptr[i])) return false;
    }
    return true;
}

static bool lt_line_indent_char(unsigned char c) {
    return c == ' ' || c == '\t';
}

typedef struct {
    const char *ptr;
    size_t bytes;
} lt_line;

lt_str lt_str_trim_indent(lt_str value) {
    size_t line_count = 1;
    for (size_t i = 0; i < value.bytes; i++) {
        if (value.ptr[i] == '\n') line_count++;
    }
    lt_line *lines = (lt_line *)lt_alloc(line_count * sizeof(lt_line));
    size_t n = 0;
    size_t start = 0;
    for (size_t i = 0; i <= value.bytes; i++) {
        if (i == value.bytes || value.ptr[i] == '\n') {
            lines[n].ptr = value.ptr + start;
            lines[n].bytes = i - start;
            n++;
            start = i + 1;
        }
    }
    size_t first = 0;
    if (n > 0 && lt_line_blank(lines[0].ptr, lines[0].bytes)) first = 1;
    size_t last = n;
    while (last > first && lt_line_blank(lines[last - 1].ptr, lines[last - 1].bytes)) {
        last--;
    }
    const char *prefix = NULL;
    size_t indent = 0;
    for (size_t i = first; i < last; i++) {
        if (lt_line_blank(lines[i].ptr, lines[i].bytes)) continue;
        size_t count = 0;
        while (count < lines[i].bytes &&
               lt_line_indent_char((unsigned char)lines[i].ptr[count])) {
            count++;
        }
        if (prefix == NULL) {
            prefix = lines[i].ptr;
            indent = count;
        } else {
            size_t common = 0;
            while (common < indent && common < count &&
                   lines[i].ptr[common] == prefix[common]) {
                common++;
            }
            indent = common;
        }
    }
    lt_buf buf = lt_buf_new();
    for (size_t i = first; i < last; i++) {
        if (i != first) lt_buf_cstr(&buf, "\n");
        if (lt_line_blank(lines[i].ptr, lines[i].bytes)) continue;
        size_t skip = 0;
        while (skip < lines[i].bytes && skip < indent &&
               lt_line_indent_char((unsigned char)lines[i].ptr[skip])) {
            skip++;
        }
        lt_str line = {lines[i].ptr + skip, lines[i].bytes - skip};
        lt_buf_str(&buf, line);
    }
    return lt_buf_finish(&buf);
}

lt_list lt_str_split(lt_str value, lt_str separator) {
    if (separator.bytes == 0) return lt_str_chars(value);
    lt_list list = lt_list_new(sizeof(lt_str));
    size_t start = 0;
    size_t index = 0;
    while (index + separator.bytes <= value.bytes) {
        if (memcmp(value.ptr + index, separator.ptr, separator.bytes) == 0) {
            lt_str part = {value.ptr + start, index - start};
            list = lt_list_push(list, &part);
            index += separator.bytes;
            start = index;
        } else {
            index++;
        }
    }
    lt_str tail = {value.ptr + start, value.bytes - start};
    return lt_list_push(list, &tail);
}

lt_list lt_str_chars(lt_str value) {
    lt_list list = lt_list_new(sizeof(lt_str));
    size_t offset = 0;
    while (offset < value.bytes) {
        size_t width = lt_utf8_width((unsigned char)value.ptr[offset]);
        if (width > value.bytes - offset) width = value.bytes - offset;
        lt_str ch = {value.ptr + offset, width};
        list = lt_list_push(list, &ch);
        offset += width;
    }
    return list;
}

bool lt_str_char_at(lt_str value, int64_t index, lt_str *out) {
    if (index < 0) return false;
    size_t offset = 0;
    size_t current = 0;
    while (offset < value.bytes) {
        size_t width = lt_utf8_width((unsigned char)value.ptr[offset]);
        if (width > value.bytes - offset) width = value.bytes - offset;
        if (current == (size_t)index) {
            if (out != NULL) {
                lt_str ch = {value.ptr + offset, width};
                *out = ch;
            }
            return true;
        }
        offset += width;
        current++;
    }
    return false;
}

bool lt_str_parse_i64(lt_str value, int64_t *out) {
    size_t start = 0;
    size_t end = value.bytes;
    while (start < end && lt_ascii_space((unsigned char)value.ptr[start])) start++;
    while (end > start && lt_ascii_space((unsigned char)value.ptr[end - 1])) end--;
    if (start == end) return false;
    bool negative = false;
    if (value.ptr[start] == '+' || value.ptr[start] == '-') {
        negative = value.ptr[start] == '-';
        start++;
    }
    if (start == end) return false;
    uint64_t limit = negative ? (uint64_t)INT64_MAX + 1u : (uint64_t)INT64_MAX;
    uint64_t acc = 0;
    for (size_t i = start; i < end; i++) {
        unsigned char c = (unsigned char)value.ptr[i];
        if (c < '0' || c > '9') return false;
        uint64_t digit = (uint64_t)(c - '0');
        if (acc > (limit - digit) / 10) return false;
        acc = acc * 10 + digit;
    }
    if (negative) {
        if (acc == (uint64_t)INT64_MAX + 1u) {
            *out = INT64_MIN;
        } else {
            *out = -(int64_t)acc;
        }
    } else {
        *out = (int64_t)acc;
    }
    return true;
}

bool lt_str_parse_f64(lt_str value, double *out) {
    size_t start = 0;
    size_t end = value.bytes;
    while (start < end && lt_ascii_space((unsigned char)value.ptr[start])) start++;
    while (end > start && lt_ascii_space((unsigned char)value.ptr[end - 1])) end--;
    if (start == end) return false;
    size_t len = end - start;
    char *text = (char *)lt_alloc(len + 1);
    memcpy(text, value.ptr + start, len);
    text[len] = '\0';
    char *stop = NULL;
    double result = strtod(text, &stop);
    if (stop != text + len) return false;
    if (!isfinite(result)) return false;
    *out = result;
    return true;
}

void lt_expect_true_str(bool value, lt_str detail, const char *where) {
    if (value) return;
    lt_failures++;
    if (detail.bytes == 0) {
        fprintf(stderr, "FAIL %s\n", where);
    } else {
        fprintf(stderr, "FAIL %s: %.*s\n", where, (int)detail.bytes, detail.ptr);
    }
}
