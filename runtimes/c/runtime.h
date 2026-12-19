// Lingua Tungga C runtime umbrella header.
#ifndef LT_RUNTIME_H
#define LT_RUNTIME_H

#include "lt_core.h"
#include "lt_fixed.h"
#include "lt_list.h"
#include "lt_str.h"
#include "lt_utf8.h"
#include "lt_display.h"
#include "lt_map.h"
#include "lt_dict.h"
#include "lt_set.h"
#include "lt_expect.h"

/* Length-aware printing: encoded text types print every byte, including
 * U+0000; legacy Str and generated display helpers keep the C string path. */
#define lt_print(value) _Generic((value), \
    lt_ascii: lt_print_ascii, \
    lt_utf8: lt_print_utf8, \
    lt_utf16: lt_print_utf16, \
    lt_utf32: lt_print_utf32, \
    default: (lt_print))(value)

#endif
