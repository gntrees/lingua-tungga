// Lingua Tungga C runtime (expect domain).
#ifndef LT_EXPECT_H
#define LT_EXPECT_H

#include "lt_core.h"

/* --- tests ------------------------------------------------------------- */
void lt_expect_eq_i64(int64_t left, int64_t right, const char *where);
void lt_expect_ne_i64(int64_t left, int64_t right, const char *where);
void lt_expect_eq_bool(bool left, bool right, const char *where);
void lt_expect_ne_bool(bool left, bool right, const char *where);
void lt_expect_true(bool value, const char *where);
void lt_expect_false(bool value, const char *where);
void lt_expect_contains(bool ok, lt_utf8 needle, const char *where);
void lt_expect_shape(bool ok, const char *expected, lt_utf8 actual, const char *where);
int lt_test_failures(void);

#endif
