/* Hand-written C view of the Rust spike. The emitter will generate this. */
#ifndef SHOP_ABI_H
#define SHOP_ABI_H

#include <stddef.h>
#include <stdint.h>

typedef struct { const uint8_t *ptr; size_t len; } LtStr;

typedef struct {
    LtStr title;
    int64_t pages;
} Book;

typedef struct { int64_t v[2]; } ArrI64x2;

typedef struct { ArrI64x2 cells; } Grid;

typedef struct { int64_t reference; } GenrePayload;

typedef struct {
    uint8_t tag;
    GenrePayload payload;
} Genre;

typedef struct {
    uint8_t tag;
    Book value;
} OptBook;

typedef union { int64_t ok; LtStr err; } ResI64StrPayload;

typedef struct {
    uint8_t tag;
    ResI64StrPayload payload;
} ResI64Str;

Book shop_book(LtStr title, int64_t pages);
Grid shop_make_grid(int64_t a, int64_t b);
OptBook shop_first_cell(Grid grid);
Genre shop_label(Book book);
OptBook shop_parse(LtStr text);
int64_t shop_iadd(int64_t a, int64_t b);
int64_t shop_imul(int64_t a, int64_t b);
int64_t shop_str_len(LtStr text);
ResI64Str shop_result_ok(int64_t value);
ResI64Str shop_result_err(const char *ptr, size_t len);

size_t shop_sizeof_book(void);
size_t shop_offsetof_book_pages(void);
size_t shop_sizeof_grid(void);
size_t shop_sizeof_genre(void);
size_t shop_offsetof_genre_payload(void);
size_t shop_sizeof_optbook(void);
size_t shop_offsetof_optbook_value(void);
size_t shop_sizeof_result(void);
size_t shop_offsetof_result_payload(void);

#endif
