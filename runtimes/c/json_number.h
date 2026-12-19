// Lingua Tungga C runtime (JSON number lexeme type).
#ifndef LT_JSON_NUMBER_H
#define LT_JSON_NUMBER_H

#include "lt_core.h"

typedef struct {
    const uint8_t *data;
    size_t len;
} lt_json_number;

bool lt_json_number_valid(const uint8_t *data, size_t len);
bool lt_json_number_parse(const uint8_t *data, size_t len, lt_json_number *out);
bool lt_json_number_eq(lt_json_number a, lt_json_number b);
int lt_json_number_cmp(lt_json_number a, lt_json_number b);
lt_utf8 lt_json_number_disp(lt_json_number value);
void lt_validate_json_number(lt_json_number value);

#endif
