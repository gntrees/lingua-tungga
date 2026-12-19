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

/* --- text <-> bytes conversions ---------------------------------------- */

static bool lt_bytes_text_utf8(const uint8_t *data, size_t len) {
    return lt_bytes_utf8(data, len);
}

static bool lt_bytes_text_utf32_valid(const uint32_t *data, size_t len) {
    for (size_t index = 0; index < len; index++) {
        uint32_t cp = data[index];
        if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
    }
    return true;
}

static lt_bytes lt_bytes_from_copy(const uint8_t *data, size_t len) {
    lt_bytes out = {NULL, 0};
    if (len == 0) return out;
    uint8_t *copy = (uint8_t *)lt_alloc(len);
    memcpy(copy, data, len);
    out.data = copy;
    out.len = len;
    return out;
}

bool lt_ascii_to_bytes(lt_ascii value, lt_bytes *out) {
    for (size_t index = 0; index < value.len; index++) {
        if (value.data[index] > 0x7F) return false;
    }
    if (out != NULL) *out = lt_bytes_from_copy(value.data, value.len);
    return true;
}

bool lt_utf8_to_bytes(lt_utf8 value, lt_bytes *out) {
    if (!lt_bytes_text_utf8(value.data, value.len)) return false;
    if (out != NULL) *out = lt_bytes_from_copy(value.data, value.len);
    return true;
}

bool lt_utf16_to_bytes_le(lt_utf16 value, lt_bytes *out) {
    size_t bytes = value.len * 2;
    uint8_t *data = (uint8_t *)lt_alloc(bytes == 0 ? 1 : bytes);
    for (size_t index = 0; index < value.len; index++) {
        data[index * 2] = (uint8_t)(value.data[index] & 0xFF);
        data[index * 2 + 1] = (uint8_t)(value.data[index] >> 8);
    }
    if (out != NULL) out->data = data, out->len = bytes;
    return true;
}

bool lt_utf16_to_bytes_be(lt_utf16 value, lt_bytes *out) {
    size_t bytes = value.len * 2;
    uint8_t *data = (uint8_t *)lt_alloc(bytes == 0 ? 1 : bytes);
    for (size_t index = 0; index < value.len; index++) {
        data[index * 2] = (uint8_t)(value.data[index] >> 8);
        data[index * 2 + 1] = (uint8_t)(value.data[index] & 0xFF);
    }
    if (out != NULL) out->data = data, out->len = bytes;
    return true;
}

bool lt_utf32_to_bytes_le(lt_utf32 value, lt_bytes *out) {
    if (!lt_bytes_text_utf32_valid(value.data, value.len)) return false;
    size_t bytes = value.len * 4;
    uint8_t *data = (uint8_t *)lt_alloc(bytes == 0 ? 1 : bytes);
    for (size_t index = 0; index < value.len; index++) {
        uint32_t cp = value.data[index];
        data[index * 4] = (uint8_t)(cp & 0xFF);
        data[index * 4 + 1] = (uint8_t)((cp >> 8) & 0xFF);
        data[index * 4 + 2] = (uint8_t)((cp >> 16) & 0xFF);
        data[index * 4 + 3] = (uint8_t)((cp >> 24) & 0xFF);
    }
    if (out != NULL) out->data = data, out->len = bytes;
    return true;
}

bool lt_utf32_to_bytes_be(lt_utf32 value, lt_bytes *out) {
    if (!lt_bytes_text_utf32_valid(value.data, value.len)) return false;
    size_t bytes = value.len * 4;
    uint8_t *data = (uint8_t *)lt_alloc(bytes == 0 ? 1 : bytes);
    for (size_t index = 0; index < value.len; index++) {
        uint32_t cp = value.data[index];
        data[index * 4] = (uint8_t)((cp >> 24) & 0xFF);
        data[index * 4 + 1] = (uint8_t)((cp >> 16) & 0xFF);
        data[index * 4 + 2] = (uint8_t)((cp >> 8) & 0xFF);
        data[index * 4 + 3] = (uint8_t)(cp & 0xFF);
    }
    if (out != NULL) out->data = data, out->len = bytes;
    return true;
}

bool lt_bytes_to_ascii(lt_bytes value, lt_ascii *out) {
    for (size_t index = 0; index < value.len; index++) {
        if (value.data[index] > 0x7F) return false;
    }
    if (out != NULL) {
        uint8_t *data = (uint8_t *)lt_alloc(value.len == 0 ? 1 : value.len);
        if (value.len > 0) memcpy(data, value.data, value.len);
        out->data = data;
        out->len = value.len;
    }
    return true;
}

bool lt_bytes_to_utf8(lt_bytes value, lt_utf8 *out) {
    if (!lt_bytes_text_utf8(value.data, value.len)) return false;
    if (out != NULL) {
        uint8_t *data = (uint8_t *)lt_alloc(value.len == 0 ? 1 : value.len);
        if (value.len > 0) memcpy(data, value.data, value.len);
        out->data = data;
        out->len = value.len;
    }
    return true;
}

bool lt_bytes_to_utf16_le(lt_bytes value, lt_utf16 *out) {
    if (value.len % 2 != 0) return false;
    size_t count = value.len / 2;
    uint16_t *data = (uint16_t *)lt_alloc((count + 1) * sizeof(uint16_t));
    for (size_t index = 0; index < count; index++) {
        data[index] = (uint16_t)(value.data[index * 2] |
                                 ((uint16_t)value.data[index * 2 + 1] << 8));
    }
    if (out != NULL) out->data = data, out->len = count;
    return true;
}

bool lt_bytes_to_utf16_be(lt_bytes value, lt_utf16 *out) {
    if (value.len % 2 != 0) return false;
    size_t count = value.len / 2;
    uint16_t *data = (uint16_t *)lt_alloc((count + 1) * sizeof(uint16_t));
    for (size_t index = 0; index < count; index++) {
        data[index] = (uint16_t)(((uint16_t)value.data[index * 2] << 8) |
                                 value.data[index * 2 + 1]);
    }
    if (out != NULL) out->data = data, out->len = count;
    return true;
}

bool lt_bytes_to_utf32_le(lt_bytes value, lt_utf32 *out) {
    if (value.len % 4 != 0) return false;
    size_t count = value.len / 4;
    uint32_t *data = (uint32_t *)lt_alloc((count + 1) * sizeof(uint32_t));
    for (size_t index = 0; index < count; index++) {
        const uint8_t *chunk = value.data + index * 4;
        uint32_t cp = (uint32_t)chunk[0] | ((uint32_t)chunk[1] << 8) |
                      ((uint32_t)chunk[2] << 16) | ((uint32_t)chunk[3] << 24);
        if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
        data[index] = cp;
    }
    if (out != NULL) out->data = data, out->len = count;
    return true;
}

bool lt_bytes_to_utf32_be(lt_bytes value, lt_utf32 *out) {
    if (value.len % 4 != 0) return false;
    size_t count = value.len / 4;
    uint32_t *data = (uint32_t *)lt_alloc((count + 1) * sizeof(uint32_t));
    for (size_t index = 0; index < count; index++) {
        const uint8_t *chunk = value.data + index * 4;
        uint32_t cp = ((uint32_t)chunk[0] << 24) | ((uint32_t)chunk[1] << 16) |
                      ((uint32_t)chunk[2] << 8) | (uint32_t)chunk[3];
        if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
        data[index] = cp;
    }
    if (out != NULL) out->data = data, out->len = count;
    return true;
}
