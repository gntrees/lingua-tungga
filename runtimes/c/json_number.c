#include "lt_runtime.h"
#include <string.h>

bool lt_json_number_valid(const uint8_t *data, size_t len) {
    size_t i = 0;
    if (len == 0) return false;
    if (data[i] == '-') i++;
    if (i >= len) return false;
    if (data[i] == '0') {
        i++;
        if (i < len && data[i] >= '0' && data[i] <= '9') return false;
    } else if (data[i] >= '1' && data[i] <= '9') {
        i++;
        while (i < len && data[i] >= '0' && data[i] <= '9') i++;
    } else {
        return false;
    }
    if (i < len && data[i] == '.') {
        i++;
        size_t start = i;
        while (i < len && data[i] >= '0' && data[i] <= '9') i++;
        if (i == start) return false;
    }
    if (i < len && (data[i] == 'e' || data[i] == 'E')) {
        i++;
        if (i < len && (data[i] == '+' || data[i] == '-')) i++;
        size_t start = i;
        while (i < len && data[i] >= '0' && data[i] <= '9') i++;
        if (i == start) return false;
    }
    return i == len;
}

bool lt_json_number_parse(const uint8_t *data, size_t len, lt_json_number *out) {
    if (!lt_json_number_valid(data, len)) return false;
    uint8_t *copy = (uint8_t *)lt_alloc(len);
    if (len > 0) memcpy(copy, data, len);
    out->data = copy;
    out->len = len;
    return true;
}

bool lt_json_number_eq(lt_json_number a, lt_json_number b) {
    return a.len == b.len && (a.len == 0 || memcmp(a.data, b.data, a.len) == 0);
}

int lt_json_number_cmp(lt_json_number a, lt_json_number b) {
    size_t n = a.len < b.len ? a.len : b.len;
    int cmp = n == 0 ? 0 : memcmp(a.data, b.data, n);
    if (cmp < 0) return -1;
    if (cmp > 0) return 1;
    if (a.len < b.len) return -1;
    if (a.len > b.len) return 1;
    return 0;
}

lt_utf8 lt_json_number_disp(lt_json_number value) {
    char *text = (char *)lt_alloc(value.len + 1);
    if (value.len > 0) memcpy(text, value.data, value.len);
    text[value.len] = '\0';
    lt_utf8 out = {(const uint8_t *)text, value.len};
    return out;
}

void lt_validate_json_number(lt_json_number value) {
    if (!lt_json_number_valid(value.data, value.len)) {
        lt_panic("invalid JsonNumber");
    }
}
