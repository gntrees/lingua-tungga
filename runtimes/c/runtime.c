#include "lt_runtime.h"

#undef lt_print

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Internal cross-section declarations so the runtime compiles even when a
 * domain header is gated out of the generated package. */
bool lt_utf8_eq(lt_utf8 left, lt_utf8 right);
int lt_utf8_cmp(lt_utf8 left, lt_utf8 right);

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
/* Live bytes in the arena (never decreases before a reset) and its high-water
 * mark. The limit is opt-in: 0 means unlimited. */
static LT_THREAD_LOCAL size_t lt_arena_live = 0;
static LT_THREAD_LOCAL size_t lt_arena_max = 0;
static LT_THREAD_LOCAL size_t lt_arena_max_bytes = 0;
static LT_THREAD_LOCAL bool lt_arena_limit_loaded = false;
static LT_THREAD_LOCAL jmp_buf *lt_alloc_jmp = NULL;

jmp_buf *lt_alloc_set_jmp(jmp_buf *handler) {
    jmp_buf *previous = lt_alloc_jmp;
    lt_alloc_jmp = handler;
    return previous;
}

static void lt_alloc_failed(void) {
    if (lt_alloc_jmp != NULL) {
        longjmp(*lt_alloc_jmp, 1);
    }
    abort();
}

static void lt_arena_load_limit(void) {
    if (lt_arena_limit_loaded) return;
    lt_arena_limit_loaded = true;
    const char *raw = getenv("LT_ARENA_LIMIT_BYTES");
    if (raw == NULL || *raw == '\0') return;
    char *end = NULL;
    unsigned long long parsed = strtoull(raw, &end, 10);
    if (end == raw || (end != NULL && *end != '\0')) return;
    lt_arena_max_bytes = (size_t)parsed;
}

void lt_arena_set_limit(size_t bytes) {
    lt_arena_limit_loaded = true;
    lt_arena_max_bytes = bytes;
}

size_t lt_arena_limit(void) { return lt_arena_max_bytes; }

size_t lt_arena_used(void) { return lt_arena_live; }

size_t lt_arena_peak(void) { return lt_arena_max; }

void *lt_alloc(size_t bytes) {
    const size_t align = 16;
    bytes = (bytes + align - 1) & ~(align - 1);
    if (bytes == 0) {
        bytes = align;
    }
    lt_arena_load_limit();
    if (bytes > ((size_t)-1) - lt_arena_live) {
        fprintf(stderr,
                "lt: arena exhausted: allocation of %zu bytes overflows the "
                "arena counter; call lt_arena_reset() between batches\n",
                bytes);
        lt_alloc_failed();
        return NULL;
    }
    if (lt_arena_max_bytes != 0 && lt_arena_live + bytes > lt_arena_max_bytes) {
        fprintf(stderr,
                "lt: arena limit reached: %zu live bytes + %zu requested > "
                "LT_ARENA_LIMIT_BYTES=%zu; call lt_arena_reset() between "
                "batches or raise the limit\n",
                lt_arena_live, bytes, lt_arena_max_bytes);
        lt_alloc_failed();
        return NULL;
    }
    LtBlock *block = lt_thread_blocks;
    if (block == NULL || block->cap - block->used < bytes) {
        size_t cap = bytes > 65536 ? bytes : 65536;
        block = (LtBlock *)malloc(sizeof(LtBlock));
        if (block == NULL) {
            fprintf(stderr, "lt: arena block header allocation of %zu bytes failed\n",
                    sizeof(LtBlock));
            lt_alloc_failed();
            return NULL;
        }
        block->data = (unsigned char *)malloc(cap);
        if (block->data == NULL) {
            fprintf(stderr, "lt: arena block allocation of %zu bytes failed; "
                            "call lt_arena_reset() between batches\n",
                    cap);
            free(block);
            lt_alloc_failed();
            return NULL;
        }
        block->used = 0;
        block->cap = cap;
        block->next = lt_thread_blocks;
        lt_thread_blocks = block;
    }
    void *ptr = block->data + block->used;
    block->used += bytes;
    lt_arena_live += bytes;
    if (lt_arena_live > lt_arena_max) lt_arena_max = lt_arena_live;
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
    lt_arena_live = 0;
}

void *lt_arena_exchange(void *blocks) {
    void *previous = (void *)lt_thread_blocks;
    lt_thread_blocks = (LtBlock *)blocks;
    /* Keep the accounting attached to whichever arena list is installed. */
    size_t live = 0;
    for (LtBlock *block = lt_thread_blocks; block != NULL; block = block->next) {
        live += block->used;
    }
    lt_arena_live = live;
    if (live > lt_arena_max) lt_arena_max = live;
    return previous;
}

/* --- UTF-8 ------------------------------------------------------------- */

static size_t lt_utf8_width(unsigned char lead) {
    if (lead < 0x80) return 1;
    if ((lead & 0xE0) == 0xC0) return 2;
    if ((lead & 0xF0) == 0xE0) return 3;
    if ((lead & 0xF8) == 0xF0) return 4;
    return 1;
}

/* --- builder ----------------------------------------------------------- */

lt_buf lt_buf_new(void) {
    lt_buf buf = {NULL, 0, 0};
    return buf;
}

static void lt_buf_reserve(lt_buf *buf, size_t extra) {
    const size_t limit = (size_t)PTRDIFF_MAX;
    if (extra >= limit || buf->len >= limit - extra) {
        lt_panic("text buffer too large");
        return;
    }
    size_t need = buf->len + extra + 1;
    if (need <= buf->cap) return;
    size_t cap = buf->cap == 0 ? 64 : buf->cap;
    while (cap < need) {
        if (cap > limit / 2) {
            cap = need;
            break;
        }
        cap *= 2;
    }
    char *data = (char *)lt_alloc(cap);
    if (buf->data != NULL) {
        memcpy(data, buf->data, buf->len);
    }
    buf->data = data;
    buf->cap = cap;
}

void lt_buf_bytes(lt_buf *buf, const char *data, size_t bytes) {
    if (bytes == 0) return;
    if (bytes > (size_t)PTRDIFF_MAX) {
        lt_panic("text buffer too large");
        return;
    }
    lt_buf_reserve(buf, bytes);
    memcpy(buf->data + buf->len, data, bytes);
    buf->len += bytes;
    buf->data[buf->len] = '\0';
}

void lt_buf_cstr(lt_buf *buf, const char *value) {
    if (value == NULL) return;
    lt_buf_bytes(buf, value, strlen(value));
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

void lt_buf_bool(lt_buf *buf, bool value) {
    lt_buf_cstr(buf, value ? "true" : "false");
}

/* --- display ----------------------------------------------------------- */

lt_utf8 lt_disp_i64(int64_t value) {
    char text[32];
    snprintf(text, sizeof(text), "%lld", (long long)value);
    size_t len = strlen(text);
    char *data = (char *)lt_alloc(len + 1);
    memcpy(data, text, len + 1);
    lt_utf8 out = {(const uint8_t *)data, len};
    return out;
}

lt_utf8 lt_disp_bool(bool value) {
    const char *text = value ? "true" : "false";
    lt_utf8 out = {(const uint8_t *)text, value ? 4 : 5};
    return out;
}

lt_utf8 lt_disp_unit(void) {
    lt_utf8 out = {(const uint8_t *)"()", 2};
    return out;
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

void lt_expect_contains(bool ok, lt_utf8 needle, const char *where) {
    if (!ok) {
        lt_failures++;
        fprintf(stderr, "FAIL %s: expected container to contain ", where);
        if (needle.len > 0) fwrite(needle.data, 1, needle.len, stderr);
        fputc('\n', stderr);
    }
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

// In-place push when the ownership pass proved `list` has a single owner:
// reuse the existing capacity instead of allocating a fresh buffer per push.
lt_list lt_list_push_mut(lt_list list, const void *elem) {
    size_t es = list.elem_size;
    if (list.cap > list.len && list.data != NULL) {
        lt_copy_bytes(list.data + list.len * es, elem, es);
        list.len += 1;
        return list;
    }
    return lt_list_push(list, elem);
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

lt_utf8 lt_list_disp(lt_list *list, lt_utf8 (*disp)(const void *)) {
    lt_buf buf = lt_buf_new();
    lt_buf_cstr(&buf, "List(");
    if (list != NULL) {
        for (size_t i = 0; i < list->len; i++) {
            if (i != 0) lt_buf_cstr(&buf, ", ");
            lt_buf_utf8(&buf, disp(list->data + i * list->elem_size));
        }
    }
    lt_buf_cstr(&buf, ")");
    return lt_buf_finish_utf8(&buf);
}

/* --- immutable maps ---------------------------------------------------- */

/* Capacity policy shared by the containers: grow geometrically so an in-place
 * insert is amortized O(1) and the arena does not receive O(n^2) garbage. */
static size_t lt_container_next_cap(size_t cap, size_t need) {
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

lt_map lt_map_new(size_t ksize, size_t vsize,
                  bool (*eq)(const void *, const void *),
                  int (*cmp)(const void *, const void *)) {
    lt_map map = {NULL, NULL, 0, ksize, vsize, eq, cmp, 0};
    return map;
}

/* Reserve room for `need` entries, keeping the existing ones. Growing uses a
 * fresh arena block; the old arrays stay behind in the arena, so this only
 * pays off when the capacity actually doubles per growth (log n blocks). */
static void lt_map_reserve(lt_map *map, size_t need) {
    if (map->cap >= need) return;
    size_t cap = lt_container_next_cap(map->cap, need);
    unsigned char *keys = (unsigned char *)lt_alloc(cap * map->ksize);
    unsigned char *vals = (unsigned char *)lt_alloc(cap * map->vsize);
    lt_copy_bytes(keys, map->keys, map->len * map->ksize);
    lt_copy_bytes(vals, map->vals, map->len * map->vsize);
    map->keys = keys;
    map->vals = vals;
    map->cap = cap;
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
        map.cap = map.len;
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
    map.cap = new_len;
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
        map.cap = 0;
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
    map.cap = new_len;
    return map;
}


/* In-place variants: the ownership pass proved this value is the only owner, so
 * the reserved capacity can be reused and the tail shifted in place. */
lt_map lt_map_insert_mut(lt_map map, const void *key, const void *value) {
    size_t ks = map.ksize, vs = map.vsize;
    size_t index = 0;
    if (lt_map_lookup(&map, key, &index)) {
        lt_copy_bytes(map.vals + index * vs, value, vs);
        return map;
    }
    size_t pos = lt_map_position(&map, key);
    lt_map_reserve(&map, map.len + 1);
    memmove(map.keys + (pos + 1) * ks, map.keys + pos * ks, (map.len - pos) * ks);
    memmove(map.vals + (pos + 1) * vs, map.vals + pos * vs, (map.len - pos) * vs);
    lt_copy_bytes(map.keys + pos * ks, key, ks);
    lt_copy_bytes(map.vals + pos * vs, value, vs);
    map.len += 1;
    return map;
}

lt_map lt_map_remove_mut(lt_map map, const void *key) {
    size_t index = 0;
    if (!lt_map_lookup(&map, key, &index)) return map;
    size_t ks = map.ksize, vs = map.vsize;
    size_t new_len = map.len - 1;
    memmove(map.keys + index * ks, map.keys + (index + 1) * ks,
            (new_len - index) * ks);
    memmove(map.vals + index * vs, map.vals + (index + 1) * vs,
            (new_len - index) * vs);
    map.len = new_len;
    if (new_len == 0) {
        map.cap = 0;
        map.keys = NULL;
        map.vals = NULL;
    }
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

int lt_map_cmp(lt_map *a, lt_map *b, int (*key_cmp)(const void *, const void *),
               int (*value_cmp)(const void *, const void *)) {
    size_t n = a->len < b->len ? a->len : b->len;
    for (size_t i = 0; i < n; i++) {
        const void *left_key = a->keys + i * a->ksize;
        const void *right_key = b->keys + i * b->ksize;
        int step = 0;
        if (key_cmp != NULL) {
            step = key_cmp(left_key, right_key);
        } else if (a->ksize != 0) {
            step = memcmp(left_key, right_key, a->ksize);
        }
        if (step != 0) return step < 0 ? -1 : 1;
        const void *left = a->vals + i * a->vsize;
        const void *right = b->vals + i * b->vsize;
        if (value_cmp != NULL) {
            step = value_cmp(left, right);
        } else if (a->vsize != 0) {
            step = memcmp(left, right, a->vsize);
        }
        if (step != 0) return step < 0 ? -1 : 1;
    }
    return a->len < b->len ? -1 : (a->len > b->len ? 1 : 0);
}

lt_utf8 lt_map_disp(lt_map *map, lt_utf8 (*key_disp)(const void *),
                    lt_utf8 (*value_disp)(const void *)) {
    lt_buf buf = lt_buf_new();
    lt_buf_cstr(&buf, "Map(");
    for (size_t i = 0; i < map->len; i++) {
        if (i != 0) lt_buf_cstr(&buf, ", ");
        lt_buf_utf8(&buf, key_disp(map->keys + i * map->ksize));
        lt_buf_cstr(&buf, ": ");
        lt_buf_utf8(&buf, value_disp(map->vals + i * map->vsize));
    }
    lt_buf_cstr(&buf, ")");
    return lt_buf_finish_utf8(&buf);
}

/* --- immutable dicts --------------------------------------------------- */

lt_dict lt_dict_new(size_t vsize) {
    lt_dict dict = {NULL, NULL, 0, vsize, 0};
    return dict;
}

static void lt_dict_reserve(lt_dict *dict, size_t need) {
    if (dict->cap >= need) return;
    size_t cap = lt_container_next_cap(dict->cap, need);
    lt_utf8 *keys = (lt_utf8 *)lt_alloc(cap * sizeof(lt_utf8));
    unsigned char *vals = (unsigned char *)lt_alloc(cap * dict->vsize);
    if (dict->len > 0) {
        lt_copy_bytes(keys, dict->keys, dict->len * sizeof(lt_utf8));
        lt_copy_bytes(vals, dict->vals, dict->len * dict->vsize);
    }
    dict->keys = keys;
    dict->vals = vals;
    dict->cap = cap;
}

static bool lt_dict_lookup(const lt_dict *dict, lt_utf8 key, size_t *index) {
    for (size_t i = 0; i < dict->len; i++) {
        if (lt_utf8_eq(dict->keys[i], key)) {
            *index = i;
            return true;
        }
    }
    return false;
}

lt_dict lt_dict_insert(lt_dict dict, lt_utf8 key, const void *value) {
    size_t vs = dict.vsize;
    size_t index = 0;
    if (lt_dict_lookup(&dict, key, &index)) {
        unsigned char *vals = (unsigned char *)lt_alloc(dict.len * vs);
        if (dict.len > 0) lt_copy_bytes(vals, dict.vals, dict.len * vs);
        lt_copy_bytes(vals + index * vs, value, vs);
        dict.vals = vals;
        dict.cap = dict.len;
        return dict;
    }
    size_t new_len = dict.len + 1;
    lt_utf8 *keys = (lt_utf8 *)lt_alloc(new_len * sizeof(lt_utf8));
    unsigned char *vals = (unsigned char *)lt_alloc(new_len * vs);
    if (dict.len > 0) {
        lt_copy_bytes(keys, dict.keys, dict.len * sizeof(lt_utf8));
        lt_copy_bytes(vals, dict.vals, dict.len * vs);
    }
    keys[dict.len] = key;
    lt_copy_bytes(vals + dict.len * vs, value, vs);
    dict.keys = keys;
    dict.vals = vals;
    dict.len = new_len;
    dict.cap = new_len;
    return dict;
}

lt_dict lt_dict_remove(lt_dict dict, lt_utf8 key) {
    size_t index = 0;
    if (!lt_dict_lookup(&dict, key, &index)) return dict;
    size_t vs = dict.vsize;
    size_t new_len = dict.len - 1;
    if (new_len == 0) {
        dict.keys = NULL;
        dict.vals = NULL;
        dict.len = 0;
        dict.cap = 0;
        return dict;
    }
    lt_utf8 *keys = (lt_utf8 *)lt_alloc(new_len * sizeof(lt_utf8));
    unsigned char *vals = (unsigned char *)lt_alloc(new_len * vs);
    if (index > 0) {
        lt_copy_bytes(keys, dict.keys, index * sizeof(lt_utf8));
        lt_copy_bytes(vals, dict.vals, index * vs);
    }
    lt_copy_bytes(keys + index, dict.keys + index + 1,
                  (new_len - index) * sizeof(lt_utf8));
    lt_copy_bytes(vals + index * vs, dict.vals + (index + 1) * vs,
                  (new_len - index) * vs);
    dict.keys = keys;
    dict.vals = vals;
    dict.len = new_len;
    dict.cap = new_len;
    return dict;
}

/* In-place variants for uniquely owned dicts: reuse capacity, keep `len` and
 * shift the tail instead of rebuilding both arrays. */
lt_dict lt_dict_insert_mut(lt_dict dict, lt_utf8 key, const void *value) {
    size_t vs = dict.vsize;
    size_t index = 0;
    if (lt_dict_lookup(&dict, key, &index)) {
        lt_copy_bytes(dict.vals + index * vs, value, vs);
        return dict;
    }
    lt_dict_reserve(&dict, dict.len + 1);
    dict.keys[dict.len] = key;
    lt_copy_bytes(dict.vals + dict.len * vs, value, vs);
    dict.len += 1;
    return dict;
}

lt_dict lt_dict_remove_mut(lt_dict dict, lt_utf8 key) {
    size_t index = 0;
    if (!lt_dict_lookup(&dict, key, &index)) return dict;
    size_t vs = dict.vsize;
    size_t new_len = dict.len - 1;
    memmove(dict.keys + index, dict.keys + index + 1,
            (new_len - index) * sizeof(lt_utf8));
    memmove(dict.vals + index * vs, dict.vals + (index + 1) * vs,
            (new_len - index) * vs);
    dict.len = new_len;
    if (new_len == 0) {
        dict.cap = 0;
        dict.keys = NULL;
        dict.vals = NULL;
    }
    return dict;
}

void *lt_dict_get(lt_dict *dict, lt_utf8 key) {
    size_t index = 0;
    if (dict == NULL || !lt_dict_lookup(dict, key, &index)) return NULL;
    return dict->vals + index * dict->vsize;
}

size_t lt_dict_len(const lt_dict *dict) {
    return dict == NULL ? 0 : dict->len;
}

lt_list lt_dict_keys(lt_dict *dict) {
    lt_list list = lt_list_new(sizeof(lt_utf8));
    if (dict->len > 0) {
        list.data = (unsigned char *)lt_alloc(dict->len * sizeof(lt_utf8));
        lt_copy_bytes(list.data, dict->keys, dict->len * sizeof(lt_utf8));
    }
    list.len = list.cap = dict->len;
    return list;
}

lt_list lt_dict_values(lt_dict *dict) {
    lt_list list = lt_list_new(dict->vsize);
    if (dict->len > 0) {
        list.data = (unsigned char *)lt_alloc(dict->len * dict->vsize);
        lt_copy_bytes(list.data, dict->vals, dict->len * dict->vsize);
    }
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

static void lt_dict_sorted_order(const lt_dict *dict, size_t *order) {
    for (size_t i = 0; i < dict->len; i++) order[i] = i;
    for (size_t i = 1; i < dict->len; i++) {
        size_t current = order[i];
        size_t j = i;
        while (j > 0 && lt_utf8_cmp(dict->keys[order[j - 1]], dict->keys[current]) > 0) {
            order[j] = order[j - 1];
            j--;
        }
        order[j] = current;
    }
}

int lt_dict_cmp(lt_dict *a, lt_dict *b, int (*value_cmp)(const void *, const void *)) {
    size_t *left_order = (size_t *)lt_alloc(a->len * sizeof(size_t));
    size_t *right_order = (size_t *)lt_alloc(b->len * sizeof(size_t));
    lt_dict_sorted_order(a, left_order);
    lt_dict_sorted_order(b, right_order);
    size_t n = a->len < b->len ? a->len : b->len;
    for (size_t i = 0; i < n; i++) {
        size_t left_index = left_order[i];
        size_t right_index = right_order[i];
        int step = lt_utf8_cmp(a->keys[left_index], b->keys[right_index]);
        if (step != 0) return step < 0 ? -1 : 1;
        const void *left = a->vals + left_index * a->vsize;
        const void *right = b->vals + right_index * b->vsize;
        if (value_cmp != NULL) {
            step = value_cmp(left, right);
        } else if (a->vsize != 0) {
            step = memcmp(left, right, a->vsize);
        }
        if (step != 0) return step < 0 ? -1 : 1;
    }
    return a->len < b->len ? -1 : (a->len > b->len ? 1 : 0);
}

lt_utf8 lt_dict_disp(lt_dict *dict, lt_utf8 (*value_disp)(const void *)) {
    lt_buf buf = lt_buf_new();
    lt_buf_cstr(&buf, "Dict(");
    for (size_t i = 0; i < dict->len; i++) {
        if (i != 0) lt_buf_cstr(&buf, ", ");
        lt_buf_utf8(&buf, dict->keys[i]);
        lt_buf_cstr(&buf, ": ");
        lt_buf_utf8(&buf, value_disp(dict->vals + i * dict->vsize));
    }
    lt_buf_cstr(&buf, ")");
    return lt_buf_finish_utf8(&buf);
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

bool lt_set_is_subset(lt_set a, lt_set b) {
    size_t es = a.elem_size;
    for (size_t i = 0; i < a.len; i++) {
        if (!lt_set_contains(&b, a.data + i * es)) return false;
    }
    return true;
}

bool lt_set_is_superset(lt_set a, lt_set b) {
    return lt_set_is_subset(b, a);
}

lt_set lt_set_symmetric_difference(lt_set a, lt_set b) {
    lt_set left = lt_set_difference(a, b);
    lt_set right = lt_set_difference(b, a);
    return lt_set_union(left, right);
}

bool lt_set_eq(lt_set *a, lt_set *b) {
    if (a->len != b->len) return false;
    for (size_t i = 0; i < a->len; i++) {
        if (!lt_set_contains(b, a->data + i * a->elem_size)) return false;
    }
    return true;
}

int lt_set_cmp(lt_set *a, lt_set *b, int (*elem_cmp)(const void *, const void *)) {
    size_t n = a->len < b->len ? a->len : b->len;
    for (size_t i = 0; i < n; i++) {
        const void *left = a->data + i * a->elem_size;
        const void *right = b->data + i * b->elem_size;
        int step = 0;
        if (elem_cmp != NULL) {
            step = elem_cmp(left, right);
        } else if (a->elem_size != 0) {
            step = memcmp(left, right, a->elem_size);
        }
        if (step != 0) return step < 0 ? -1 : 1;
    }
    return a->len < b->len ? -1 : (a->len > b->len ? 1 : 0);
}

lt_utf8 lt_set_disp(lt_set *set, lt_utf8 (*elem_disp)(const void *)) {
    lt_buf buf = lt_buf_new();
    lt_buf_cstr(&buf, "Set(");
    for (size_t i = 0; i < set->len; i++) {
        if (i != 0) lt_buf_cstr(&buf, ", ");
        lt_buf_utf8(&buf, elem_disp(set->data + i * set->elem_size));
    }
    lt_buf_cstr(&buf, ")");
    return lt_buf_finish_utf8(&buf);
}

/* --- encoded text types (Utf8/Utf16/Utf32/Ascii) ------------------------ */

lt_ascii lt_ascii_lit(const uint8_t *ptr, size_t len) {
    lt_ascii out = {ptr, len};
    return out;
}

lt_utf8 lt_utf8_lit(const char *ptr, size_t bytes) {
    lt_utf8 out = {(const uint8_t *)(ptr == NULL ? "" : ptr), ptr == NULL ? 0 : bytes};
    return out;
}

lt_utf16 lt_utf16_lit(const uint16_t *ptr, size_t len) {
    lt_utf16 out = {ptr, len};
    return out;
}

lt_utf32 lt_utf32_lit(const uint32_t *ptr, size_t len) {
    lt_utf32 out = {ptr, len};
    return out;
}

static bool lt_text_decode_utf8(const uint8_t *data, size_t len, size_t *pos, uint32_t *cp) {
    if (*pos >= len) return false;
    uint8_t lead = data[(*pos)++];
    if (lead < 0x80) {
        *cp = lead;
        return true;
    }
    int need;
    uint32_t value;
    uint32_t min;
    if ((lead & 0xE0) == 0xC0) {
        need = 1;
        value = lead & 0x1F;
        min = 0x80;
    } else if ((lead & 0xF0) == 0xE0) {
        need = 2;
        value = lead & 0x0F;
        min = 0x800;
    } else if ((lead & 0xF8) == 0xF0) {
        need = 3;
        value = lead & 0x07;
        min = 0x10000;
    } else {
        return false;
    }
    if (len - *pos < (size_t)need) return false;
    for (int index = 0; index < need; index++) {
        uint8_t next = data[(*pos)++];
        if ((next & 0xC0) != 0x80) return false;
        value = (value << 6) | (uint32_t)(next & 0x3F);
    }
    if (value < min || value > 0x10FFFF || (value >= 0xD800 && value <= 0xDFFF)) return false;
    *cp = value;
    return true;
}

static bool lt_text_utf8_valid(const uint8_t *data, size_t len) {
    size_t pos = 0;
    uint32_t cp = 0;
    while (pos < len) {
        if (!lt_text_decode_utf8(data, len, &pos, &cp)) return false;
    }
    return true;
}

static size_t lt_text_utf8_count(const uint8_t *data, size_t len) {
    size_t pos = 0;
    size_t count = 0;
    uint32_t cp = 0;
    while (pos < len) {
        if (!lt_text_decode_utf8(data, len, &pos, &cp)) {
            pos++;
        }
        count++;
    }
    return count;
}

static bool lt_text_utf16_scalar(const uint16_t *data, size_t len, size_t *pos, uint32_t *cp) {
    if (*pos >= len) return false;
    uint16_t unit = data[(*pos)++];
    if (unit >= 0xD800 && unit <= 0xDBFF) {
        if (*pos >= len) return false;
        uint16_t low = data[(*pos)++];
        if (low < 0xDC00 || low > 0xDFFF) return false;
        *cp = 0x10000 + (((uint32_t)(unit - 0xD800)) << 10) + (uint32_t)(low - 0xDC00);
        return true;
    }
    if (unit >= 0xDC00 && unit <= 0xDFFF) return false;
    *cp = unit;
    return true;
}

static bool lt_text_utf16_valid(const uint16_t *data, size_t len) {
    size_t pos = 0;
    uint32_t cp = 0;
    while (pos < len) {
        if (!lt_text_utf16_scalar(data, len, &pos, &cp)) return false;
    }
    return true;
}

static bool lt_text_utf32_valid(const uint32_t *data, size_t len) {
    for (size_t index = 0; index < len; index++) {
        uint32_t cp = data[index];
        if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
    }
    return true;
}

static bool lt_text_ascii_valid(const uint8_t *data, size_t len) {
    for (size_t index = 0; index < len; index++) {
        if (data[index] > 0x7F) return false;
    }
    return true;
}

static void lt_text_buf_append(lt_buf *buf, const uint8_t *data, size_t bytes) {
    if (bytes == 0) return;
    if (bytes > (size_t)PTRDIFF_MAX) {
        lt_panic("text buffer too large");
        return;
    }
    lt_buf_reserve(buf, bytes);
    memcpy(buf->data + buf->len, data, bytes);
    buf->len += bytes;
    buf->data[buf->len] = '\0';
}

void lt_buf_ascii(lt_buf *buf, lt_ascii value) {
    lt_text_buf_append(buf, value.data, value.len);
}

void lt_buf_utf8(lt_buf *buf, lt_utf8 value) {
    lt_text_buf_append(buf, value.data, value.len);
}

lt_utf8 lt_buf_finish_utf8(lt_buf *buf) {
    lt_buf_reserve(buf, 0);
    buf->data[buf->len] = '\0';
    lt_utf8 out = {(const uint8_t *)buf->data, buf->len};
    return out;
}

static void lt_text_append_utf16_utf8(lt_buf *buf, lt_utf16 value) {
    size_t pos = 0;
    uint32_t cp = 0;
    while (pos < value.len) {
        size_t before = pos;
        if (!lt_text_utf16_scalar(value.data, value.len, &pos, &cp)) {
            pos = before + 1;
            lt_buf_char(buf, 0xFFFD);
        } else {
            lt_buf_char(buf, cp);
        }
    }
}

void lt_buf_utf16(lt_buf *buf, lt_utf16 value) {
    lt_text_append_utf16_utf8(buf, value);
}

void lt_buf_utf32(lt_buf *buf, lt_utf32 value) {
    for (size_t index = 0; index < value.len; index++) {
        uint32_t cp = value.data[index];
        if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;
        lt_buf_char(buf, cp);
    }
}

/* --- lengths ----------------------------------------------------------- */

uint64_t lt_ascii_len(lt_ascii value) { return (uint64_t)value.len; }
uint64_t lt_utf16_len(lt_utf16 value) { return (uint64_t)value.len; }
uint64_t lt_utf32_len(lt_utf32 value) { return (uint64_t)value.len; }
uint64_t lt_utf8_len(lt_utf8 value) {
    return (uint64_t)lt_text_utf8_count(value.data, value.len);
}

/* --- slices ------------------------------------------------------------ */

lt_ascii lt_ascii_slice(lt_ascii value, uint64_t start, uint64_t end) {
    uint64_t length = value.len;
    if (start > length) start = length;
    if (end > length) end = length;
    if (start > end) start = end;
    lt_ascii out = {value.data == NULL ? NULL : value.data + start, (size_t)(end - start)};
    return out;
}

lt_utf16 lt_utf16_slice(lt_utf16 value, uint64_t start, uint64_t end) {
    uint64_t length = value.len;
    if (start > length) start = length;
    if (end > length) end = length;
    if (start > end) start = end;
    lt_utf16 out = {value.data == NULL ? NULL : value.data + start, (size_t)(end - start)};
    return out;
}

lt_utf32 lt_utf32_slice(lt_utf32 value, uint64_t start, uint64_t end) {
    uint64_t length = value.len;
    if (start > length) start = length;
    if (end > length) end = length;
    if (start > end) start = end;
    lt_utf32 out = {value.data == NULL ? NULL : value.data + start, (size_t)(end - start)};
    return out;
}

static size_t lt_text_utf8_offset(lt_utf8 value, uint64_t index, bool *ok) {
    size_t pos = 0;
    uint64_t count = 0;
    uint32_t cp = 0;
    *ok = true;
    while (pos < value.len && count < index) {
        size_t before = pos;
        if (!lt_text_decode_utf8(value.data, value.len, &pos, &cp)) {
            pos = before + 1;
        }
        count++;
    }
    if (pos > value.len) pos = value.len;
    return pos;
}

lt_utf8 lt_utf8_slice(lt_utf8 value, uint64_t start, uint64_t end) {
    uint64_t length = lt_utf8_len(value);
    if (start > length) start = length;
    if (end > length) end = length;
    if (start > end) start = end;
    bool ok = true;
    size_t from = lt_text_utf8_offset(value, start, &ok);
    size_t to = lt_text_utf8_offset(value, end, &ok);
    lt_utf8 out = {value.data == NULL ? NULL : value.data + from, to - from};
    return out;
}

/* --- element get/index/chars ------------------------------------------ */

bool lt_ascii_get(lt_ascii value, uint64_t index, uint8_t *out) {
    if (index >= value.len) return false;
    if (out != NULL) *out = value.data[index];
    return true;
}

bool lt_utf16_get(lt_utf16 value, uint64_t index, uint16_t *out) {
    if (index >= value.len) return false;
    if (out != NULL) *out = value.data[index];
    return true;
}

bool lt_utf32_get(lt_utf32 value, uint64_t index, uint32_t *out) {
    if (index >= value.len) return false;
    if (out != NULL) *out = value.data[index];
    return true;
}

bool lt_utf8_get(lt_utf8 value, uint64_t index, uint32_t *out) {
    size_t pos = 0;
    uint64_t count = 0;
    uint32_t cp = 0;
    while (pos < value.len) {
        size_t before = pos;
        if (!lt_text_decode_utf8(value.data, value.len, &pos, &cp)) {
            pos = before + 1;
            cp = 0xFFFD;
        }
        if (count == index) {
            if (out != NULL) *out = cp;
            return true;
        }
        count++;
    }
    return false;
}

bool lt_ascii_index(lt_ascii value, uint64_t index, lt_ascii *out) {
    if (index >= value.len) return false;
    lt_ascii item = {value.data + index, 1};
    if (out != NULL) *out = item;
    return true;
}

bool lt_utf16_index(lt_utf16 value, uint64_t index, lt_utf16 *out) {
    if (index >= value.len) return false;
    lt_utf16 item = {value.data + index, 1};
    if (out != NULL) *out = item;
    return true;
}

bool lt_utf32_index(lt_utf32 value, uint64_t index, lt_utf32 *out) {
    if (index >= value.len) return false;
    lt_utf32 item = {value.data + index, 1};
    if (out != NULL) *out = item;
    return true;
}

bool lt_utf8_index(lt_utf8 value, uint64_t index, lt_utf8 *out) {
    size_t pos = 0;
    uint64_t count = 0;
    uint32_t cp = 0;
    while (pos < value.len) {
        size_t before = pos;
        if (!lt_text_decode_utf8(value.data, value.len, &pos, &cp)) {
            pos = before + 1;
        }
        if (count == index) {
            lt_utf8 item = {value.data + before, pos - before};
            if (out != NULL) *out = item;
            return true;
        }
        count++;
    }
    return false;
}

lt_list lt_ascii_chars(lt_ascii value) {
    lt_list out = lt_list_new(sizeof(lt_ascii));
    for (size_t index = 0; index < value.len; index++) {
        lt_ascii item = {value.data + index, 1};
        out = lt_list_push(out, &item);
    }
    return out;
}

lt_list lt_utf16_chars(lt_utf16 value) {
    lt_list out = lt_list_new(sizeof(lt_utf16));
    for (size_t index = 0; index < value.len; index++) {
        lt_utf16 item = {value.data + index, 1};
        out = lt_list_push(out, &item);
    }
    return out;
}

lt_list lt_utf32_chars(lt_utf32 value) {
    lt_list out = lt_list_new(sizeof(lt_utf32));
    for (size_t index = 0; index < value.len; index++) {
        lt_utf32 item = {value.data + index, 1};
        out = lt_list_push(out, &item);
    }
    return out;
}

lt_list lt_utf8_chars(lt_utf8 value) {
    lt_list out = lt_list_new(sizeof(lt_utf8));
    size_t pos = 0;
    uint32_t cp = 0;
    while (pos < value.len) {
        size_t before = pos;
        if (!lt_text_decode_utf8(value.data, value.len, &pos, &cp)) {
            pos = before + 1;
        }
        lt_utf8 item = {value.data + before, pos - before};
        out = lt_list_push(out, &item);
    }
    return out;
}

/* --- eq / cmp / display ------------------------------------------------ */

bool lt_ascii_eq(lt_ascii left, lt_ascii right) {
    return left.len == right.len &&
           (left.len == 0 || memcmp(left.data, right.data, left.len) == 0);
}

int lt_ascii_cmp(lt_ascii left, lt_ascii right) {
    size_t limit = left.len < right.len ? left.len : right.len;
    if (limit > 0) {
        int step = memcmp(left.data, right.data, limit);
        if (step != 0) return step < 0 ? -1 : 1;
    }
    if (left.len == right.len) return 0;
    return left.len < right.len ? -1 : 1;
}

bool lt_utf8_eq(lt_utf8 left, lt_utf8 right) {
    return left.len == right.len &&
           (left.len == 0 || memcmp(left.data, right.data, left.len) == 0);
}

int lt_utf8_cmp(lt_utf8 left, lt_utf8 right) {
    size_t limit = left.len < right.len ? left.len : right.len;
    if (limit > 0) {
        int step = memcmp(left.data, right.data, limit);
        if (step != 0) return step < 0 ? -1 : 1;
    }
    if (left.len == right.len) return 0;
    return left.len < right.len ? -1 : 1;
}

bool lt_utf16_eq(lt_utf16 left, lt_utf16 right) {
    if (left.len != right.len) return false;
    for (size_t index = 0; index < left.len; index++) {
        if (left.data[index] != right.data[index]) return false;
    }
    return true;
}

int lt_utf16_cmp(lt_utf16 left, lt_utf16 right) {
    size_t limit = left.len < right.len ? left.len : right.len;
    for (size_t index = 0; index < limit; index++) {
        if (left.data[index] != right.data[index]) {
            return left.data[index] < right.data[index] ? -1 : 1;
        }
    }
    if (left.len == right.len) return 0;
    return left.len < right.len ? -1 : 1;
}

bool lt_utf32_eq(lt_utf32 left, lt_utf32 right) {
    if (left.len != right.len) return false;
    for (size_t index = 0; index < left.len; index++) {
        if (left.data[index] != right.data[index]) return false;
    }
    return true;
}

int lt_utf32_cmp(lt_utf32 left, lt_utf32 right) {
    size_t limit = left.len < right.len ? left.len : right.len;
    for (size_t index = 0; index < limit; index++) {
        if (left.data[index] != right.data[index]) {
            return left.data[index] < right.data[index] ? -1 : 1;
        }
    }
    if (left.len == right.len) return 0;
    return left.len < right.len ? -1 : 1;
}

lt_utf8 lt_disp_ascii(lt_ascii value) {
    lt_utf8 out = {value.data, value.len};
    return out;
}

lt_utf8 lt_disp_utf8(lt_utf8 value) {
    return value;
}

lt_utf8 lt_disp_ascii_utf8(lt_ascii value) {
    lt_buf buf = lt_buf_new();
    lt_buf_ascii(&buf, value);
    return lt_buf_finish_utf8(&buf);
}

lt_utf8 lt_disp_utf16(lt_utf16 value) {
    lt_buf buf = lt_buf_new();
    lt_buf_utf16(&buf, value);
    return lt_buf_finish_utf8(&buf);
}

lt_utf8 lt_disp_utf16_utf8(lt_utf16 value) {
    return lt_disp_utf16(value);
}

lt_utf8 lt_disp_utf32(lt_utf32 value) {
    lt_buf buf = lt_buf_new();
    lt_buf_utf32(&buf, value);
    return lt_buf_finish_utf8(&buf);
}

lt_utf8 lt_disp_utf32_utf8(lt_utf32 value) {
    return lt_disp_utf32(value);
}

static void lt_print_bytes_line(const char *data, size_t len) {
    if (len > 0 && data != NULL) fwrite(data, 1, len, stdout);
    fputc('\n', stdout);
}

void lt_print_ascii(lt_ascii value) {
    lt_print_bytes_line((const char *)value.data, value.len);
}

void lt_print_utf8(lt_utf8 value) {
    lt_print_bytes_line((const char *)value.data, value.len);
}

void lt_print_utf16(lt_utf16 value) {
    lt_buf buf = lt_buf_new();
    lt_buf_utf16(&buf, value);
    lt_print_bytes_line(buf.data, buf.len);
}

void lt_print_utf32(lt_utf32 value) {
    lt_buf buf = lt_buf_new();
    lt_buf_utf32(&buf, value);
    lt_print_bytes_line(buf.data, buf.len);
}

/* --- validation -------------------------------------------------------- */

bool lt_ascii_valid(lt_ascii value) {
    return lt_text_ascii_valid(value.data, value.len);
}

bool lt_utf8_valid(lt_utf8 value) {
    return lt_text_utf8_valid(value.data, value.len);
}

bool lt_utf16_valid(lt_utf16 value) {
    (void)value;
    return true;
}

bool lt_utf32_valid(lt_utf32 value) {
    return lt_text_utf32_valid(value.data, value.len);
}

void lt_validate_ascii(lt_ascii value) {
    if (!lt_ascii_valid(value)) {
        lt_panic("Ascii contains a byte above 0x7F");
    }
}

void lt_validate_utf8(lt_utf8 value) {
    if (!lt_utf8_valid(value)) {
        lt_panic("Utf8 contains invalid UTF-8");
    }
}

void lt_validate_utf16(lt_utf16 value) {
    (void)value;
}

void lt_validate_utf32(lt_utf32 value) {
    if (!lt_utf32_valid(value)) {
        lt_panic("Utf32 contains a lone surrogate or out-of-range scalar");
    }
}

/* --- conversions ------------------------------------------------------- */

static lt_ascii lt_text_ascii_copy(const uint8_t *data, size_t len) {
    uint8_t *copy = (uint8_t *)lt_alloc(len == 0 ? 1 : len);
    if (len > 0) memcpy(copy, data, len);
    lt_ascii out = {copy, len};
    return out;
}

static lt_utf8 lt_text_utf8_from_points(const uint32_t *points, size_t count) {
    lt_buf buf = lt_buf_new();
    for (size_t index = 0; index < count; index++) {
        lt_buf_char(&buf, points[index]);
    }
    return lt_buf_finish_utf8(&buf);
}

static lt_utf16 lt_text_utf16_from_points(const uint32_t *points, size_t count) {
    uint16_t *data = (uint16_t *)lt_alloc((count * 2 + 1) * sizeof(uint16_t));
    size_t len = 0;
    for (size_t index = 0; index < count; index++) {
        uint32_t cp = points[index];
        if (cp <= 0xFFFF) {
            data[len++] = (uint16_t)cp;
        } else {
            cp -= 0x10000;
            data[len++] = (uint16_t)(0xD800 + (cp >> 10));
            data[len++] = (uint16_t)(0xDC00 + (cp & 0x3FF));
        }
    }
    lt_utf16 out = {data, len};
    return out;
}


bool lt_ascii_to_ascii(lt_ascii value, lt_ascii *out) {
    if (!lt_text_ascii_valid(value.data, value.len)) return false;
    if (out != NULL) *out = lt_text_ascii_copy(value.data, value.len);
    return true;
}

bool lt_utf8_to_utf8(lt_utf8 value, lt_utf8 *out) {
    if (!lt_text_utf8_valid(value.data, value.len)) return false;
    if (out != NULL) *out = value;
    return true;
}

bool lt_utf16_to_utf16(lt_utf16 value, lt_utf16 *out) {
    if (out != NULL) *out = value;
    return true;
}

bool lt_utf32_to_utf32(lt_utf32 value, lt_utf32 *out) {
    if (!lt_text_utf32_valid(value.data, value.len)) return false;
    if (out != NULL) *out = value;
    return true;
}

bool lt_ascii_to_utf8(lt_ascii value, lt_utf8 *out) {
    if (!lt_text_ascii_valid(value.data, value.len)) return false;
    if (out != NULL) out->data = value.data, out->len = value.len;
    return true;
}

bool lt_ascii_to_utf16(lt_ascii value, lt_utf16 *out) {
    if (!lt_text_ascii_valid(value.data, value.len)) return false;
    uint16_t *data = (uint16_t *)lt_alloc((value.len + 1) * sizeof(uint16_t));
    for (size_t index = 0; index < value.len; index++) data[index] = value.data[index];
    if (out != NULL) out->data = data, out->len = value.len;
    return true;
}

bool lt_ascii_to_utf32(lt_ascii value, lt_utf32 *out) {
    if (!lt_text_ascii_valid(value.data, value.len)) return false;
    uint32_t *data = (uint32_t *)lt_alloc((value.len + 1) * sizeof(uint32_t));
    for (size_t index = 0; index < value.len; index++) data[index] = value.data[index];
    if (out != NULL) out->data = data, out->len = value.len;
    return true;
}

bool lt_utf8_to_ascii(lt_utf8 value, lt_ascii *out) {
    size_t pos = 0;
    uint32_t cp = 0;
    uint8_t *data = (uint8_t *)lt_alloc(value.len + 1);
    size_t len = 0;
    while (pos < value.len) {
        if (!lt_text_decode_utf8(value.data, value.len, &pos, &cp) || cp > 0x7F) return false;
        data[len++] = (uint8_t)cp;
    }
    if (out != NULL) out->data = data, out->len = len;
    return true;
}

bool lt_utf8_to_utf16(lt_utf8 value, lt_utf16 *out) {
    size_t pos = 0;
    uint32_t cp = 0;
    uint16_t *data = (uint16_t *)lt_alloc((value.len * 2 + 1) * sizeof(uint16_t));
    size_t len = 0;
    while (pos < value.len) {
        if (!lt_text_decode_utf8(value.data, value.len, &pos, &cp)) return false;
        if (cp <= 0xFFFF) {
            data[len++] = (uint16_t)cp;
        } else {
            cp -= 0x10000;
            data[len++] = (uint16_t)(0xD800 + (cp >> 10));
            data[len++] = (uint16_t)(0xDC00 + (cp & 0x3FF));
        }
    }
    if (out != NULL) out->data = data, out->len = len;
    return true;
}

bool lt_utf8_to_utf32(lt_utf8 value, lt_utf32 *out) {
    size_t pos = 0;
    uint32_t cp = 0;
    uint32_t *data = (uint32_t *)lt_alloc((value.len + 1) * sizeof(uint32_t));
    size_t len = 0;
    while (pos < value.len) {
        if (!lt_text_decode_utf8(value.data, value.len, &pos, &cp)) return false;
        data[len++] = cp;
    }
    if (out != NULL) out->data = data, out->len = len;
    return true;
}

bool lt_utf16_to_ascii(lt_utf16 value, lt_ascii *out) {
    uint8_t *data = (uint8_t *)lt_alloc(value.len + 1);
    size_t len = 0;
    size_t pos = 0;
    uint32_t cp = 0;
    while (pos < value.len) {
        if (!lt_text_utf16_scalar(value.data, value.len, &pos, &cp) || cp > 0x7F) return false;
        data[len++] = (uint8_t)cp;
    }
    if (out != NULL) out->data = data, out->len = len;
    return true;
}

bool lt_utf16_to_utf8(lt_utf16 value, lt_utf8 *out) {
    if (!lt_text_utf16_valid(value.data, value.len)) return false;
    lt_buf buf = lt_buf_new();
    for (size_t index = 0; index < value.len; index++) {
        uint32_t cp = value.data[index];
        if (cp >= 0xD800 && cp <= 0xDBFF) {
            uint32_t low = value.data[++index];
            cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
        }
        lt_buf_char(&buf, cp);
    }
    lt_utf8 result = lt_buf_finish_utf8(&buf);
    if (out != NULL) *out = result;
    return true;
}

bool lt_utf16_to_utf32(lt_utf16 value, lt_utf32 *out) {
    uint32_t *data = (uint32_t *)lt_alloc((value.len + 1) * sizeof(uint32_t));
    size_t count = 0;
    size_t pos = 0;
    uint32_t cp = 0;
    while (pos < value.len) {
        if (!lt_text_utf16_scalar(value.data, value.len, &pos, &cp)) return false;
        data[count++] = cp;
    }
    if (out != NULL) out->data = data, out->len = count;
    return true;
}

bool lt_utf32_to_ascii(lt_utf32 value, lt_ascii *out) {
    if (!lt_text_utf32_valid(value.data, value.len)) return false;
    uint8_t *data = (uint8_t *)lt_alloc(value.len + 1);
    for (size_t index = 0; index < value.len; index++) {
        if (value.data[index] > 0x7F) return false;
        data[index] = (uint8_t)value.data[index];
    }
    if (out != NULL) out->data = data, out->len = value.len;
    return true;
}

bool lt_utf32_to_utf8(lt_utf32 value, lt_utf8 *out) {
    if (!lt_text_utf32_valid(value.data, value.len)) return false;
    lt_utf8 result = lt_text_utf8_from_points(value.data, value.len);
    if (out != NULL) *out = result;
    return true;
}

bool lt_utf32_to_utf16(lt_utf32 value, lt_utf16 *out) {
    if (!lt_text_utf32_valid(value.data, value.len)) return false;
    lt_utf16 result = lt_text_utf16_from_points(value.data, value.len);
    if (out != NULL) *out = result;
    return true;
}

/* --- full Utf8 operations --------------------------------------------- */

lt_utf8 lt_utf8_trim(lt_utf8 value) {
    size_t start = 0;
    size_t end = value.len;
    while (start < end) {
        uint8_t byte = value.data[start];
        if (byte != ' ' && byte != '\t' && byte != '\n' && byte != '\r') break;
        start++;
    }
    while (end > start) {
        uint8_t byte = value.data[end - 1];
        if (byte != ' ' && byte != '\t' && byte != '\n' && byte != '\r') break;
        end--;
    }
    lt_utf8 out = {value.data + start, end - start};
    return out;
}

static bool lt_utf8_ws_cp(uint32_t cp) {
    return (cp >= 0x0009 && cp <= 0x000D) || cp == 0x0020 || cp == 0x0085 ||
           cp == 0x00A0 || cp == 0x1680 || (cp >= 0x2000 && cp <= 0x200A) ||
           cp == 0x2028 || cp == 0x2029 || cp == 0x202F || cp == 0x205F || cp == 0x3000;
}

static bool lt_utf8_line_blank(const uint8_t *data, size_t len) {
    size_t pos = 0;
    uint32_t cp = 0;
    while (pos < len) {
        if (!lt_text_decode_utf8(data, len, &pos, &cp)) {
            pos++;
            return false;
        }
        if (!lt_utf8_ws_cp(cp)) return false;
    }
    return true;
}

static size_t lt_utf8_line_indent(const uint8_t *data, size_t len) {
    size_t pos = 0;
    size_t count = 0;
    uint32_t cp = 0;
    while (pos < len) {
        size_t before = pos;
        if (!lt_text_decode_utf8(data, len, &pos, &cp)) {
            pos = before + 1;
            break;
        }
        if (!lt_utf8_ws_cp(cp)) break;
        count++;
    }
    return count;
}

lt_utf8 lt_utf8_trim_indent(lt_utf8 value) {
    if (value.len == 0) return value;
    size_t count = 1;
    for (size_t index = 0; index < value.len; index++) {
        if (value.data[index] == '\n') count++;
    }
    size_t *starts = (size_t *)lt_alloc(count * sizeof(size_t));
    size_t *lens = (size_t *)lt_alloc(count * sizeof(size_t));
    size_t line = 0;
    size_t line_start = 0;
    for (size_t index = 0; index <= value.len; index++) {
        bool at_end = index == value.len;
        if (at_end || value.data[index] == '\n') {
            starts[line] = line_start;
            lens[line] = index - line_start;
            line++;
            line_start = index + 1;
        }
    }
    size_t first = (count > 0 && lens[0] == 0) ? 1 : 0;
    size_t last = count;
    while (last > first && lt_utf8_line_blank(value.data + starts[last - 1], lens[last - 1])) {
        last--;
    }
    size_t common = (size_t)-1;
    for (size_t index = first; index < last; index++) {
        const uint8_t *data = value.data + starts[index];
        size_t len = lens[index];
        if (lt_utf8_line_blank(data, len)) continue;
        size_t indent = lt_utf8_line_indent(data, len);
        if (common == (size_t)-1 || indent < common) common = indent;
    }
    if (common == (size_t)-1) common = 0;
    lt_buf buf = lt_buf_new();
    for (size_t index = first; index < last; index++) {
        if (index > first) lt_text_buf_append(&buf, (const uint8_t *)"\n", 1);
        const uint8_t *data = value.data + starts[index];
        size_t len = lens[index];
        size_t pos = 0;
        size_t skipped = 0;
        uint32_t cp = 0;
        while (skipped < common && pos < len) {
            size_t before = pos;
            if (!lt_text_decode_utf8(data, len, &pos, &cp)) {
                pos = before + 1;
            }
            skipped++;
        }
        if (pos < len) lt_text_buf_append(&buf, data + pos, len - pos);
    }
    return lt_buf_finish_utf8(&buf);
}

static lt_utf8 lt_text_utf8_case(lt_utf8 value, bool upper) {
    uint8_t *data = (uint8_t *)lt_alloc(value.len == 0 ? 1 : value.len);
    for (size_t index = 0; index < value.len; index++) {
        uint8_t byte = value.data[index];
        if (upper && byte >= 'a' && byte <= 'z') byte = (uint8_t)(byte - 32);
        if (!upper && byte >= 'A' && byte <= 'Z') byte = (uint8_t)(byte + 32);
        data[index] = byte;
    }
    lt_utf8 out = {data, value.len};
    return out;
}

lt_utf8 lt_utf8_lower(lt_utf8 value) { return lt_text_utf8_case(value, false); }
lt_utf8 lt_utf8_upper(lt_utf8 value) { return lt_text_utf8_case(value, true); }

lt_list lt_utf8_split(lt_utf8 value, lt_utf8 separator) {
    lt_list out = lt_list_new(sizeof(lt_utf8));
    if (separator.len == 0) {
        size_t pos = 0;
        uint32_t cp = 0;
        while (pos < value.len) {
            size_t before = pos;
            if (!lt_text_decode_utf8(value.data, value.len, &pos, &cp)) pos = before + 1;
            lt_utf8 item = {value.data + before, pos - before};
            out = lt_list_push(out, &item);
        }
        return out;
    }
    size_t start = 0;
    size_t index = 0;
    while (index + separator.len <= value.len) {
        if (memcmp(value.data + index, separator.data, separator.len) == 0) {
            lt_utf8 item = {value.data + start, index - start};
            out = lt_list_push(out, &item);
            index += separator.len;
            start = index;
        } else {
            index++;
        }
    }
    lt_utf8 tail = {value.data + start, value.len - start};
    return lt_list_push(out, &tail);
}

uint64_t lt_utf8_byte_len(lt_utf8 value) {
    return (uint64_t)value.len;
}

uint64_t lt_utf8_utf16_len(lt_utf8 value) {
    size_t pos = 0;
    uint64_t count = 0;
    uint32_t cp = 0;
    while (pos < value.len) {
        size_t before = pos;
        if (!lt_text_decode_utf8(value.data, value.len, &pos, &cp)) {
            pos = before + 1;
            count++;
            continue;
        }
        count += cp > 0xFFFF ? 2 : 1;
    }
    return count;
}

bool lt_utf8_find(lt_utf8 value, lt_utf8 needle, uint64_t *out) {
    if (needle.len == 0) {
        if (out != NULL) *out = 0;
        return true;
    }
    if (needle.len > value.len) return false;
    for (size_t index = 0; index + needle.len <= value.len; index++) {
        if (memcmp(value.data + index, needle.data, needle.len) == 0) {
            if (out != NULL) {
                size_t pos = 0;
                uint64_t count = 0;
                uint32_t cp = 0;
                while (pos < index) {
                    size_t before = pos;
                    if (!lt_text_decode_utf8(value.data, index, &pos, &cp)) pos = before + 1;
                    count++;
                }
                *out = count;
            }
            return true;
        }
    }
    return false;
}

lt_list lt_utf8_lines(lt_utf8 value) {
    lt_list out = lt_list_new(sizeof(lt_utf8));
    if (value.len == 0) return out;
    size_t start = 0;
    for (size_t index = 0; index <= value.len; index++) {
        bool at_end = index == value.len;
        if (!at_end && value.data[index] != '\n') continue;
        if (at_end && start == value.len) break;
        size_t end = index;
        if (end > start && value.data[end - 1] == '\r') end--;
        lt_utf8 line = {value.data + start, end - start};
        out = lt_list_push(out, &line);
        start = index + 1;
    }
    return out;
}

lt_utf8 lt_utf8_repeat(lt_utf8 value, uint64_t count) {
    lt_utf8 out = {NULL, 0};
    if (count == 0 || value.len == 0) return out;
    const uint64_t max_repeat_bytes = UINT64_C(9007199254740991);
    uint64_t length = (uint64_t)value.len;
    if (count > max_repeat_bytes / length ||
        length > UINT64_MAX / count ||
        count * length > max_repeat_bytes ||
        count * length > (uint64_t)SIZE_MAX) {
        lt_panic("utf8.repeat length overflow");
    }
    size_t total = (size_t)(length * count);
    uint8_t *data = (uint8_t *)lt_alloc(total);
    for (uint64_t index = 0; index < count; index++) {
        memcpy(data + (size_t)index * value.len, value.data, value.len);
    }
    out.data = data;
    out.len = total;
    return out;
}

bool lt_utf8_starts_with(lt_utf8 value, lt_utf8 prefix) {
    return value.len >= prefix.len &&
           (prefix.len == 0 || memcmp(value.data, prefix.data, prefix.len) == 0);
}

bool lt_utf8_ends_with(lt_utf8 value, lt_utf8 suffix) {
    return value.len >= suffix.len &&
           (suffix.len == 0 ||
            memcmp(value.data + value.len - suffix.len, suffix.data, suffix.len) == 0);
}

bool lt_utf8_contains(lt_utf8 value, lt_utf8 needle) {
    if (needle.len == 0) return true;
    if (needle.len > value.len) return false;
    for (size_t index = 0; index + needle.len <= value.len; index++) {
        if (memcmp(value.data + index, needle.data, needle.len) == 0) return true;
    }
    return false;
}

lt_utf8 lt_utf8_replace(lt_utf8 value, lt_utf8 from, lt_utf8 to) {
    if (from.len == 0) return value;
    lt_buf buf = lt_buf_new();
    size_t index = 0;
    while (index < value.len) {
        if (index + from.len <= value.len &&
            memcmp(value.data + index, from.data, from.len) == 0) {
            lt_text_buf_append(&buf, to.data, to.len);
            index += from.len;
        } else {
            lt_text_buf_append(&buf, value.data + index, 1);
            index++;
        }
    }
    return lt_buf_finish_utf8(&buf);
}

bool lt_utf8_parse_int(lt_utf8 value, int64_t *out) {
    size_t start = 0;
    size_t end = value.len;
    while (start < end) {
        uint8_t byte = value.data[start];
        if (byte != ' ' && byte != '\t' && byte != '\n' && byte != '\r') break;
        start++;
    }
    while (end > start) {
        uint8_t byte = value.data[end - 1];
        if (byte != ' ' && byte != '\t' && byte != '\n' && byte != '\r') break;
        end--;
    }
    if (start >= end) return false;
    bool negative = false;
    if (value.data[start] == '+' || value.data[start] == '-') {
        negative = value.data[start] == '-';
        start++;
    }
    if (start >= end) return false;
    uint64_t limit = negative ? 9223372036854775808ULL : 9223372036854775807ULL;
    uint64_t acc = 0;
    for (size_t index = start; index < end; index++) {
        uint8_t byte = value.data[index];
        if (byte < '0' || byte > '9') return false;
        uint64_t digit = (uint64_t)(byte - '0');
        if (acc > (limit - digit) / 10) return false;
        acc = acc * 10 + digit;
    }
    if (out != NULL) {
        if (negative) {
            *out = acc == 9223372036854775808ULL ? INT64_MIN : -(int64_t)acc;
        } else {
            *out = (int64_t)acc;
        }
    }
    return true;
}

lt_utf8 lt_utf8_join(lt_list items, lt_utf8 separator) {
    lt_buf buf = lt_buf_new();
    for (size_t index = 0; index < lt_list_len(&items); index++) {
        if (index > 0) lt_text_buf_append(&buf, separator.data, separator.len);
        const lt_utf8 *item = (const lt_utf8 *)lt_list_at(&items, index);
        if (item != NULL) lt_text_buf_append(&buf, item->data, item->len);
    }
    return lt_buf_finish_utf8(&buf);
}

char *utf8_to_cstr(lt_utf8 value) {
    for (size_t index = 0; index < value.len; index++) {
        if (value.data[index] == 0) {
            lt_panic("utf8_to_cstr cannot carry U+0000");
        }
    }
    char *text = (char *)lt_alloc(value.len + 1);
    if (value.len > 0) memcpy(text, value.data, value.len);
    text[value.len] = '\0';
    return text;
}

lt_utf8 utf8_from_cstr(const char *value) {
    if (value == NULL) {
        lt_utf8 out = {NULL, 0};
        return out;
    }
    size_t len = strlen(value);
    lt_utf8 check = {(const uint8_t *)value, len};
    if (!lt_text_utf8_valid(check.data, check.len)) {
        lt_panic("utf8_from_cstr received invalid UTF-8");
    }
    uint8_t *data = (uint8_t *)lt_alloc(len == 0 ? 1 : len);
    if (len > 0) memcpy(data, value, len);
    lt_utf8 out = {data, len};
    return out;
}

char *lt_utf8_to_cstr(lt_utf8 value) { return utf8_to_cstr(value); }
lt_utf8 lt_utf8_from_cstr(const char *value) { return utf8_from_cstr(value); }

/* --- boundary parameter conversion -------------------------------------- */

lt_ascii lt_ascii_boundary(lt_ascii value) {
    uint8_t *out = (uint8_t *)lt_alloc(value.len == 0 ? 1 : value.len);
    size_t written = 0;
    size_t index = 0;
    while (index < value.len) {
        unsigned char lead = value.data[index];
        if (lead < 0x80) {
            out[written++] = lead;
            index++;
            continue;
        }
        size_t width = lt_utf8_width(lead);
        bool ok = width > 1 && index + width <= value.len;
        uint32_t cp = 0;
        if (ok) {
            for (size_t offset = 0; offset < width; offset++) {
                unsigned char b = value.data[index + offset];
                if (offset == 0) {
                    cp = width == 2 ? (b & 0x1F) : (width == 3 ? (b & 0x0F) : (b & 0x07));
                } else {
                    if ((b & 0xC0) != 0x80) { ok = false; break; }
                    cp = (cp << 6) | (b & 0x3F);
                }
            }
            if (ok) {
                bool overlong = (width == 2 && cp < 0x80) || (width == 3 && cp < 0x800) || (width == 4 && cp < 0x10000);
                if (overlong || cp > 0x10FFFF) ok = false;
            }
        }
        out[written++] = (uint8_t)'?';
        index += ok ? width : 1;
    }
    lt_ascii result = { out, written };
    return result;
}

lt_utf8 lt_utf8_boundary(lt_utf8 value) {
    lt_buf buf = lt_buf_new();
    size_t index = 0;
    while (index < value.len) {
        unsigned char lead = value.data[index];
        size_t width = lt_utf8_width(lead);
        bool ok = width != 0 && index + width <= value.len && (width > 1 || lead < 0x80);
        uint32_t cp = 0;
        if (ok) {
            for (size_t offset = 0; offset < width; offset++) {
                unsigned char b = value.data[index + offset];
                if (offset == 0) {
                    cp = width == 1 ? b : (width == 2 ? (b & 0x1F) : (width == 3 ? (b & 0x0F) : (b & 0x07)));
                } else {
                    if ((b & 0xC0) != 0x80) { ok = false; break; }
                    cp = (cp << 6) | (b & 0x3F);
                }
            }
            if (ok) {
                bool overlong = (width == 2 && cp < 0x80) || (width == 3 && cp < 0x800) || (width == 4 && cp < 0x10000);
                if (overlong || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) ok = false;
            }
        }
        if (ok) {
            lt_buf_char(&buf, cp);
            index += width;
        } else {
            lt_buf_char(&buf, 0xFFFD);
            index += 1;
        }
    }
    return lt_buf_finish_utf8(&buf);
}

lt_utf16 lt_utf16_boundary(lt_utf16 value) { return value; }

lt_utf32 lt_utf32_boundary(lt_utf32 value) {
    uint32_t *out = (uint32_t *)lt_alloc(value.len == 0 ? sizeof(uint32_t) : value.len * sizeof(uint32_t));
    for (size_t index = 0; index < value.len; index++) {
        uint32_t cp = value.data[index];
        out[index] = (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) ? 0xFFFD : cp;
    }
    lt_utf32 result = { out, value.len };
    return result;
}


void lt_expect_shape(bool ok, const char *expected, lt_utf8 actual, const char *where) {
    if (!ok) {
        lt_failures++;
        fprintf(stderr, "FAIL %s: expected %s, got ", where, expected);
        if (actual.len > 0) fwrite(actual.data, 1, actual.len, stderr);
        fputc('\n', stderr);
    }
}

/* --- hex / base64 ------------------------------------------------------ */

static const char lt_hex_digits[] = "0123456789abcdef";

lt_utf8 lt_hex_encode(lt_bytes value) {
    lt_buf buf = lt_buf_new();
    for (size_t i = 0; i < value.len; i++) {
        uint8_t b = value.data[i];
        char pair[2] = {lt_hex_digits[b >> 4], lt_hex_digits[b & 0x0f]};
        lt_buf_bytes(&buf, pair, 2);
    }
    return lt_buf_finish_utf8(&buf);
}

static int lt_hex_nibble(uint8_t b) {
    if (b >= '0' && b <= '9') return b - '0';
    if (b >= 'a' && b <= 'f') return b - 'a' + 10;
    if (b >= 'A' && b <= 'F') return b - 'A' + 10;
    return -1;
}

bool lt_hex_decode(lt_utf8 value, lt_bytes *out) {
    if (value.len % 2 != 0) return false;
    size_t n = value.len / 2;
    uint8_t *data = (uint8_t *)lt_alloc(n == 0 ? 1 : n);
    for (size_t i = 0; i < n; i++) {
        int hi = lt_hex_nibble(value.data[i * 2]);
        int lo = lt_hex_nibble(value.data[i * 2 + 1]);
        if (hi < 0 || lo < 0) return false;
        data[i] = (uint8_t)((hi << 4) | lo);
    }
    if (out != NULL) {
        out->data = data;
        out->len = n;
    }
    return true;
}

static const char lt_b64_alphabet[] =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

lt_utf8 lt_base64_encode(lt_bytes value) {
    lt_buf buf = lt_buf_new();
    for (size_t i = 0; i < value.len; i += 3) {
        uint8_t b0 = value.data[i];
        bool has1 = i + 1 < value.len;
        bool has2 = i + 2 < value.len;
        uint8_t b1 = has1 ? value.data[i + 1] : 0;
        uint8_t b2 = has2 ? value.data[i + 2] : 0;
        char out[4];
        out[0] = lt_b64_alphabet[b0 >> 2];
        out[1] = lt_b64_alphabet[((b0 & 3) << 4) | (b1 >> 4)];
        out[2] = has1 ? lt_b64_alphabet[((b1 & 15) << 2) | (b2 >> 6)] : '=';
        out[3] = has2 ? lt_b64_alphabet[b2 & 63] : '=';
        lt_buf_bytes(&buf, out, 4);
    }
    return lt_buf_finish_utf8(&buf);
}

static int lt_b64_value(uint8_t b) {
    if (b >= 'A' && b <= 'Z') return b - 'A';
    if (b >= 'a' && b <= 'z') return b - 'a' + 26;
    if (b >= '0' && b <= '9') return b - '0' + 52;
    if (b == '+') return 62;
    if (b == '/') return 63;
    return -1;
}

bool lt_base64_decode(lt_utf8 value, lt_bytes *out) {
    if (value.len % 4 != 0) return false;
    size_t capacity = (value.len / 4) * 3;
    uint8_t *data = (uint8_t *)lt_alloc(capacity == 0 ? 1 : capacity);
    size_t written = 0;
    for (size_t i = 0; i < value.len; i += 4) {
        bool last = i + 4 == value.len;
        uint8_t ch0 = value.data[i];
        uint8_t ch1 = value.data[i + 1];
        uint8_t ch2 = value.data[i + 2];
        uint8_t ch3 = value.data[i + 3];
        int c0 = lt_b64_value(ch0);
        int c1 = lt_b64_value(ch1);
        bool pad2 = ch2 == '=';
        bool pad3 = ch3 == '=';
        if (c0 < 0 || c1 < 0) return false;
        if (pad2 && !pad3) return false;
        if ((pad2 || pad3) && !last) return false;
        if (pad2) {
            if ((c1 & 0x0f) != 0) return false;
            data[written++] = (uint8_t)((c0 << 2) | (c1 >> 4));
            continue;
        }
        int c2 = lt_b64_value(ch2);
        if (c2 < 0) return false;
        if (pad3) {
            if ((c2 & 0x03) != 0) return false;
            data[written++] = (uint8_t)((c0 << 2) | (c1 >> 4));
            data[written++] = (uint8_t)(((c1 & 0x0f) << 4) | (c2 >> 2));
            continue;
        }
        int c3 = lt_b64_value(ch3);
        if (c3 < 0) return false;
        data[written++] = (uint8_t)((c0 << 2) | (c1 >> 4));
        data[written++] = (uint8_t)(((c1 & 0x0f) << 4) | (c2 >> 2));
        data[written++] = (uint8_t)(((c2 & 0x03) << 6) | c3);
    }
    if (out != NULL) {
        out->data = data;
        out->len = written;
    }
    return true;
}

/* --- utf8 parse helpers ------------------------------------------------ */

bool lt_utf8_parse_bool(lt_utf8 value, bool *out) {
    size_t start = 0, end = value.len;
    while (start < end) {
        uint8_t b = value.data[start];
        if (b != ' ' && b != '\t' && b != '\n' && b != '\r') break;
        start++;
    }
    while (end > start) {
        uint8_t b = value.data[end - 1];
        if (b != ' ' && b != '\t' && b != '\n' && b != '\r') break;
        end--;
    }
    size_t len = end - start;
    if (len == 4 && memcmp(value.data + start, "true", 4) == 0) {
        if (out) *out = true;
        return true;
    }
    if (len == 5 && memcmp(value.data + start, "false", 5) == 0) {
        if (out) *out = false;
        return true;
    }
    return false;
}

static bool lt_mag_fits_bits(const uint32_t words[4], uint32_t bits) {
    if (bits == 0) {
        return words[0] == 0 && words[1] == 0 && words[2] == 0 && words[3] == 0;
    }
    uint32_t used = (bits + 31) / 32;
    for (uint32_t i = used; i < 4; i++) {
        if (words[i] != 0) return false;
    }
    uint32_t rem = bits % 32;
    if (rem != 0) {
        uint32_t mask = (1u << rem) - 1u;
        if ((words[used - 1] & ~mask) != 0) return false;
    }
    return true;
}

bool lt_utf8_parse_fixed(lt_utf8 value, uint32_t bits, bool signed_kind,
                         lt_i128 *signed_out, lt_u128 *unsigned_out) {
    size_t start = 0, end = value.len;
    while (start < end) {
        uint8_t b = value.data[start];
        if (b != ' ' && b != '\t' && b != '\n' && b != '\r') break;
        start++;
    }
    while (end > start) {
        uint8_t b = value.data[end - 1];
        if (b != ' ' && b != '\t' && b != '\n' && b != '\r') break;
        end--;
    }
    if (start >= end) return false;
    bool negative = false;
    if (value.data[start] == '+' || value.data[start] == '-') {
        negative = value.data[start] == '-';
        start++;
    }
    if (start >= end) return false;
    if (!signed_kind && negative) return false;
    uint32_t words[4] = {0, 0, 0, 0};
    for (size_t i = start; i < end; i++) {
        uint8_t b = value.data[i];
        if (b < '0' || b > '9') return false;
        uint64_t carry = (uint64_t)(b - '0');
        for (int w = 0; w < 4; w++) {
            uint64_t next = (uint64_t)words[w] * 10ULL + carry;
            words[w] = (uint32_t)(next & 0xffffffffULL);
            carry = next >> 32;
        }
        if (carry != 0) return false;
    }
    if (signed_kind) {
        bool fits_less = lt_mag_fits_bits(words, bits - 1);
        uint32_t boundary_words[4] = {0, 0, 0, 0};
        uint32_t idx = (bits - 1) / 32;
        uint32_t off = (bits - 1) % 32;
        if (idx < 4) boundary_words[idx] = (off == 0) ? 1u : (1u << off);
        bool is_boundary = true;
        for (int w = 0; w < 4; w++) {
            if (words[w] != boundary_words[w]) { is_boundary = false; break; }
        }
        if (negative) {
            if (!fits_less && !is_boundary) return false;
        } else if (!fits_less || is_boundary) {
            return false;
        }
        uint64_t lo = (uint64_t)words[0] | ((uint64_t)words[1] << 32);
        uint64_t hi = (uint64_t)words[2] | ((uint64_t)words[3] << 32);
        if (negative) {
            lo = ~lo + 1ULL;
            hi = ~hi + (lo == 0 ? 1ULL : 0ULL);
        }
        if (signed_out) {
            signed_out->lo = lo;
            signed_out->hi = hi;
        }
        return true;
    }
    if (!lt_mag_fits_bits(words, bits)) return false;
    if (unsigned_out) {
        unsigned_out->lo = (uint64_t)words[0] | ((uint64_t)words[1] << 32);
        unsigned_out->hi = (uint64_t)words[2] | ((uint64_t)words[3] << 32);
    }
    return true;
}
