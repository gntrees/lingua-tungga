// Lingua Tungga C runtime (map domain).
#ifndef LT_MAP_H
#define LT_MAP_H

#include "lt_core.h"
#include "lt_list.h"

/* --- immutable maps ---------------------------------------------------- */
typedef struct {
    unsigned char *keys;
    unsigned char *vals;
    size_t len;
    size_t ksize;
    size_t vsize;
    bool (*eq)(const void *, const void *);
    int (*cmp)(const void *, const void *);
} lt_map;

lt_map lt_map_new(size_t ksize, size_t vsize,
                  bool (*eq)(const void *, const void *),
                  int (*cmp)(const void *, const void *));
lt_map lt_map_insert(lt_map map, const void *key, const void *value);
lt_map lt_map_remove(lt_map map, const void *key);
void *lt_map_get(lt_map *map, const void *key);
size_t lt_map_len(const lt_map *map);
lt_list lt_map_keys(lt_map *map);
lt_list lt_map_values(lt_map *map);
bool lt_map_eq(lt_map *a, lt_map *b, bool (*value_eq)(const void *, const void *));
lt_utf8 lt_map_disp(lt_map *map, lt_utf8 (*key_disp)(const void *),
                    lt_utf8 (*value_disp)(const void *));

#endif
