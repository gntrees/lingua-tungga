// Lingua Tungga C runtime umbrella header.
#ifndef LT_RUNTIME_H
#define LT_RUNTIME_H

#include "lt_core.h"
// __LT_DOMAIN_INCLUDES__

#define lt_print(value) _Generic((value), \
    lt_ascii: lt_print_ascii, \
    lt_utf8: lt_print_utf8, \
    lt_utf16: lt_print_utf16, \
    lt_utf32: lt_print_utf32)(value)

#endif
