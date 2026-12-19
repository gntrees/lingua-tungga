// Lingua Tungga C runtime (dict domain).
#ifndef LT_DICT_H
#define LT_DICT_H

#include "lt_core.h"
#include "lt_list.h"
#include "lt_utf8.h"

/* --- immutable dicts (insertion order) --------------------------------- */
typedef struct {
    lt_utf8 *keys;
    unsigned char *vals;
    size_t len;
    size_t vsize;
} lt_dict;

lt_dict lt_dict_new(size_t vsize);
lt_dict lt_dict_insert(lt_dict dict, lt_utf8 key, const void *value);
lt_dict lt_dict_remove(lt_dict dict, lt_utf8 key);
void *lt_dict_get(lt_dict *dict, lt_utf8 key);
size_t lt_dict_len(const lt_dict *dict);
lt_list lt_dict_keys(lt_dict *dict);
lt_list lt_dict_values(lt_dict *dict);
bool lt_dict_eq(lt_dict *a, lt_dict *b, bool (*value_eq)(const void *, const void *));
lt_utf8 lt_dict_disp(lt_dict *dict, lt_utf8 (*value_disp)(const void *));

#endif
