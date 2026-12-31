/* A plain C consumer of the generated `shop` package.
 *
 * Build with scripts/example-c.sh, which emits the package first. The header
 * is the whole contract: no LT types other than the generated `api` ones are
 * needed. Results that allocate (strings, containers) live in the thread-local
 * arena until lt_arena_reset().
 */
#include "lt_api.h"

#include <stdio.h>

int main(void) {
    shop_Book book = {
        .title = { .data = (const uint8_t *)"Dune", .len = 4 },
        .pages = 412,
    };
    if (book.pages != 412) return 1;

    shop_Genre genre = shop_label(book);
    if (genre.tag != 0) {
        fprintf(stderr, "label: expected Fiction, got tag %u\n", (unsigned)genre.tag);
        return 2;
    }

    lt_utf8 not_json = { .data = (const uint8_t *)"not json", .len = 8 };
    Lt_o_n_shop_Book missing = shop_parse(not_json);
    if (missing.tag != 0) {
        fprintf(stderr, "parse: expected None\n");
        return 3;
    }

    shop_Grid grid = { .cells = { .v = { 7, 9 } } };
    Lt_o_i64 cell = shop_first__cell(grid);
    if (cell.tag != 1 || cell.value != 7) {
        fprintf(stderr, "first_cell: expected Some(7)\n");
        return 4;
    }

    lt_arena_reset();
    return 0;
}
