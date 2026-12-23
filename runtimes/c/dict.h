// Lingua Tungga C runtime (dict domain).
#ifndef LT_DICT_H
#define LT_DICT_H

#include "lt_core.h"

lt_dict lt_dict_new(size_t vsize);
lt_dict lt_dict_insert(lt_dict dict, lt_utf8 key, const void *value);
lt_dict lt_dict_insert_mut(lt_dict dict, lt_utf8 key, const void *value);
lt_dict lt_dict_remove_mut(lt_dict dict, lt_utf8 key);
lt_dict lt_dict_remove(lt_dict dict, lt_utf8 key);
void *lt_dict_get(lt_dict *dict, lt_utf8 key);
size_t lt_dict_len(const lt_dict *dict);
lt_list lt_dict_keys(lt_dict *dict);
lt_list lt_dict_values(lt_dict *dict);
bool lt_dict_eq(lt_dict *a, lt_dict *b, bool (*value_eq)(const void *, const void *));
int lt_dict_cmp(lt_dict *a, lt_dict *b, int (*value_cmp)(const void *, const void *));
lt_utf8 lt_dict_disp(lt_dict *dict, lt_utf8 (*value_disp)(const void *));

#endif
