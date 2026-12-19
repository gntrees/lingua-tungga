// Lingua Tungga C runtime (list domain).
#ifndef LT_LIST_H
#define LT_LIST_H

#include "lt_core.h"

/* --- immutable lists --------------------------------------------------- */
typedef struct {
    unsigned char *data;
    size_t len;
    size_t cap;
    size_t elem_size;
} lt_list;

lt_list lt_list_new(size_t elem_size);
lt_list lt_list_push(lt_list list, const void *elem);
void *lt_list_at(lt_list *list, size_t index);
size_t lt_list_len(const lt_list *list);
lt_list lt_list_copy(lt_list list);
lt_list lt_list_sort(lt_list list, int (*cmp)(const void *, const void *));
lt_list lt_list_reverse(lt_list list);
lt_list lt_list_concat(lt_list a, lt_list b);
bool lt_list_eq(lt_list a, lt_list b, size_t elem_size,
                bool (*eq)(const void *, const void *));
lt_utf8 lt_list_disp(lt_list *list, lt_utf8 (*disp)(const void *));

#endif
