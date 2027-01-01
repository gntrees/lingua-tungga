// Lingua Tungga C runtime (set domain).
#ifndef LT_SET_H
#define LT_SET_H

#include "lt_core.h"

lt_set lt_set_new(size_t elem_size, int (*cmp)(const void *, const void *));
lt_set lt_set_insert(lt_set set, const void *elem);
lt_set lt_set_remove(lt_set set, const void *elem);
bool lt_set_contains(lt_set *set, const void *elem);
size_t lt_set_len(const lt_set *set);
lt_list lt_set_items(lt_set *set);
lt_set lt_set_union(lt_set a, lt_set b);
lt_set lt_set_intersect(lt_set a, lt_set b);
lt_set lt_set_difference(lt_set a, lt_set b);
bool lt_set_is_subset(lt_set a, lt_set b);
bool lt_set_is_superset(lt_set a, lt_set b);
lt_set lt_set_symmetric_difference(lt_set a, lt_set b);
bool lt_set_eq(lt_set *a, lt_set *b);
int lt_set_cmp(lt_set *a, lt_set *b, int (*elem_cmp)(const void *, const void *));
lt_utf8 lt_set_disp(lt_set *set, lt_utf8 (*elem_disp)(const void *));

#endif
