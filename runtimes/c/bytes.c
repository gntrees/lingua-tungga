#include "lt_runtime.h"

#include <stdlib.h>
#include <string.h>

static bool lt_bytes_utf8(const uint8_t *data, size_t len) {
    size_t index = 0;
    while (index < len) {
        uint8_t lead = data[index++];
        if (lead < 0x80) continue;
        int need = 0;
        uint32_t cp = 0;
        uint32_t min = 0;
        if ((lead & 0xE0) == 0xC0) { need = 1; cp = lead & 0x1F; min = 0x80; }
        else if ((lead & 0xF0) == 0xE0) { need = 2; cp = lead & 0x0F; min = 0x800; }
        else if ((lead & 0xF8) == 0xF0) { need = 3; cp = lead & 0x07; min = 0x10000; }
        else return false;
        if (len - index < (size_t)need) return false;
        for (int i = 0; i < need; i++) {
            uint8_t next = data[index++];
            if ((next & 0xC0) != 0x80) return false;
            cp = (cp << 6) | (uint32_t)(next & 0x3F);
        }
        if (cp < min || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
    }
    return true;
}

lt_bytes lt_bytes_empty(void) {
    lt_bytes value = {NULL, 0};
    return value;
}

lt_bytes lt_bytes_from_str(lt_str value) {
    lt_bytes out = {NULL, 0};
    if (value == NULL) return out;
    size_t len = strlen(value);
    if (len == 0) return out;
    uint8_t *data = (uint8_t *)lt_alloc(len);
    memcpy(data, value, len);
    out.data = data;
    out.len = len;
    return out;
}

lt_str lt_bytes_to_str(lt_bytes value) {
    if (value.len == 0) return lt_str_cstr("");
    if (value.data == NULL) return NULL;
    for (size_t index = 0; index < value.len; index++) {
        if (value.data[index] == 0) return NULL;
    }
    if (!lt_bytes_utf8(value.data, value.len)) return NULL;
    char *text = (char *)lt_alloc(value.len + 1);
    memcpy(text, value.data, value.len);
    text[value.len] = '\0';
    return text;
}

int64_t lt_bytes_len(lt_bytes value) {
    return (int64_t)value.len;
}

bool lt_bytes_get(lt_bytes value, int64_t index, int64_t *out) {
    if (index < 0 || (uint64_t)index >= (uint64_t)value.len) return false;
    if (out != NULL) *out = (int64_t)value.data[index];
    return true;
}

lt_bytes lt_bytes_slice(lt_bytes value, int64_t start, int64_t end) {
    int64_t length = (int64_t)value.len;
    if (start < 0) {
        if (start < -length) start = 0;
        else start += length;
    }
    if (end < 0) {
        if (end < -length) end = 0;
        else end += length;
    }
    if (start < 0) start = 0;
    if (end > length) end = length;
    if (end < 0) end = 0;
    if (start > length) start = length;
    if (start > end) start = end;
    size_t count = (size_t)(end - start);
    lt_bytes out = {NULL, 0};
    if (count == 0) return out;
    uint8_t *data = (uint8_t *)lt_alloc(count);
    memcpy(data, value.data + start, count);
    out.data = data;
    out.len = count;
    return out;
}

lt_bytes lt_bytes_concat(lt_bytes left, lt_bytes right) {
    size_t total = left.len + right.len;
    lt_bytes out = {NULL, 0};
    if (total == 0) return out;
    uint8_t *data = (uint8_t *)lt_alloc(total);
    if (left.len > 0) memcpy(data, left.data, left.len);
    if (right.len > 0) memcpy(data + left.len, right.data, right.len);
    out.data = data;
    out.len = total;
    return out;
}

bool lt_bytes_eq(lt_bytes left, lt_bytes right) {
    if (left.len != right.len) return false;
    if (left.len == 0) return true;
    return memcmp(left.data, right.data, left.len) == 0;
}

int lt_bytes_cmp(lt_bytes left, lt_bytes right) {
    size_t limit = left.len < right.len ? left.len : right.len;
    if (limit > 0) {
        int step = memcmp(left.data, right.data, limit);
        if (step != 0) return step < 0 ? -1 : 1;
    }
    if (left.len == right.len) return 0;
    return left.len < right.len ? -1 : 1;
}

lt_str lt_disp_bytes(lt_bytes value) {
    lt_buf buf = lt_buf_new();
    lt_buf_cstr(&buf, "Bytes(");
    for (size_t index = 0; index < value.len; index++) {
        if (index > 0) lt_buf_cstr(&buf, ", ");
        lt_buf_i64(&buf, (int64_t)value.data[index]);
    }
    lt_buf_cstr(&buf, ")");
    return lt_buf_finish(&buf);
}
