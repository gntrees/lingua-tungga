// Lingua Tungga C runtime (expect domain).
#ifndef LT_EXPECT_H
#define LT_EXPECT_H

#include "lt_core.h"

/* --- tests ------------------------------------------------------------- */
void lt_expect_eq_i64(int64_t left, int64_t right, const char *where);
void lt_expect_ne_i64(int64_t left, int64_t right, const char *where);
void lt_expect_eq_str(lt_str left, lt_str right, const char *where);
void lt_expect_ne_str(lt_str left, lt_str right, const char *where);
void lt_expect_eq_bool(bool left, bool right, const char *where);
void lt_expect_ne_bool(bool left, bool right, const char *where);
void lt_expect_true(bool value, const char *where);
void lt_expect_true_str(bool value, lt_str detail, const char *where);
void lt_expect_false(bool value, const char *where);
int lt_test_failures(void);

#endif
