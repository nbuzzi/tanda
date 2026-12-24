#include <inttypes.h>
#include <stdio.h>

#include "table.h"

int main(void) {
    Table map = {0};
    char key[32];
    for (int i = 0; i < 1000000; i++) {
        snprintf(key, sizeof key, "key%d", i);
        *table_at(&map, key) = i;
    }
    int64_t total = 0;
    for (int i = 0; i < 1000000; i++) {
        snprintf(key, sizeof key, "key%d", i);
        total += *table_at(&map, key);
    }
    printf("%zu %" PRId64 "\n", map.count, total);
}
