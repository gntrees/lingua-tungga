// Lingua Tungga C runtime (display domain).
#ifndef LT_DISPLAY_H
#define LT_DISPLAY_H

#include "lt_core.h"

/* --- display ----------------------------------------------------------- */
lt_str lt_disp_i64(int64_t value);
lt_str lt_disp_bool(bool value);
lt_str lt_disp_str(lt_str value);
lt_str lt_disp_unit(void);

#endif
