/* Plain C caller: no Rust runtime initialization, no LT runtime. */
#include "shop_abi.h"

#include <limits.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static int failures = 0;

static void check(int condition, const char *message) {
    if (!condition) {
        fprintf(stderr, "FAIL: %s\n", message);
        failures++;
    }
}

int main(void) {
    const char *title = "Dune";
    LtStr text = { (const uint8_t *)title, strlen(title) };

    Book book = shop_book(text, 412);
    check(book.pages == 412, "struct field");
    check(book.title.len == 4 && memcmp(book.title.ptr, "Dune", 4) == 0,
          "Str field");

    Grid grid = shop_make_grid(7, 9);
    check(grid.cells.v[0] == 7 && grid.cells.v[1] == 9, "array by value");

    OptBook cell = shop_first_cell(grid);
    check(cell.tag == 0, "Option tag");
    check(cell.value.pages == 7, "Option payload");

    Genre genre = shop_label(book);
    check(genre.tag == 1, "enum tag");
    check(genre.payload.reference == 412, "enum payload");

    LtStr empty = { NULL, 0 };
    OptBook none = shop_parse(empty);
    check(none.tag == 0, "parse none");
    OptBook some = shop_parse(text);
    check(some.tag == 1 && some.value.pages == 4, "parse some");

    check(shop_iadd(INT64_MAX, 1) == INT64_MIN, "wrapping add");
    check(shop_imul(INT64_C(1) << 62, 4) == 0, "wrapping mul");

    const char *utf8 = "h\xc3\xa9llo"; /* héllo */
    LtStr wide = { (const uint8_t *)utf8, strlen(utf8) };
    check(shop_str_len(wide) == 5, "code points, not bytes");

    ResI64Str ok = shop_result_ok(42);
    check(ok.tag == 0 && ok.payload.ok == 42, "Result ok");
    const char *err = "nope";
    ResI64Str bad = shop_result_err(err, strlen(err));
    check(bad.tag == 1 && bad.payload.err.len == 4, "Result err");
    check(memcmp(bad.payload.err.ptr, "nope", 4) == 0, "Result err payload");

    check(shop_sizeof_book() == sizeof(Book), "Book size");
    check(shop_offsetof_book_pages() == offsetof(Book, pages), "Book pages offset");
    check(shop_sizeof_grid() == sizeof(Grid), "Grid size");
    check(shop_sizeof_genre() == sizeof(Genre), "Genre size");
    check(shop_offsetof_genre_payload() == offsetof(Genre, payload), "Genre payload offset");
    check(shop_sizeof_optbook() == sizeof(OptBook), "OptBook size");
    check(shop_offsetof_optbook_value() == offsetof(OptBook, value), "OptBook value offset");
    check(shop_sizeof_result() == sizeof(ResI64Str), "Result size");
    check(shop_offsetof_result_payload() == offsetof(ResI64Str, payload), "Result payload offset");

    if (failures == 0) {
        printf("rust-abi spike: ok\n");
    }
    return failures == 0 ? 0 : 1;
}
