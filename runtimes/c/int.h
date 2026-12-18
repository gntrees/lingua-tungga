// Lingua Tungga C runtime (int domain).
#ifndef LT_INT_H
#define LT_INT_H

#include "lt_core.h"

/* --- Int: i64 two's-complement wrapping -------------------------------- */
int64_t lt_iadd(int64_t a, int64_t b);
int64_t lt_isub(int64_t a, int64_t b);
int64_t lt_imul(int64_t a, int64_t b);
int64_t lt_idiv(int64_t a, int64_t b);
int64_t lt_irem(int64_t a, int64_t b);
int64_t lt_ineg(int64_t value);

#endif
