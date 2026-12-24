// C has no usual CSV reader. The file has no quoted fields, so splitting at the commas is enough here.
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "table.h"

typedef struct {
    char region[32];
    int64_t count, units;
    double revenue;
} Group;

static int by_revenue(const void *a, const void *b) {
    double x = ((const Group *)a)->revenue, y = ((const Group *)b)->revenue;
    return (x < y) - (x > y);
}

int main(void) {
    FILE *file = fopen("sales.csv", "rb");
    if (!file) {
        perror("sales.csv");
        return 1;
    }
    Table places = {0};  // from a region to its place in `groups`, counted from 1
    Group *groups = NULL;
    char line[1024];
    if (!fgets(line, sizeof line, file)) return 1;  // the names of the columns
    while (fgets(line, sizeof line, file)) {
        strtok(line, ",");
        const char *region = strtok(NULL, ",");
        strtok(NULL, ",");
        const char *units_text = strtok(NULL, ","), *price_text = strtok(NULL, ",");
        if (!price_text) {
            fputs("a row is too short\n", stderr);
            return 1;
        }
        int64_t *place = table_at(&places, region);
        if (*place == 0) {
            *place = (int64_t)places.count;
            groups = realloc(groups, places.count * sizeof *groups);
            if (!groups) abort();
            Group *group = &groups[*place - 1];
            memset(group, 0, sizeof *group);
            snprintf(group->region, sizeof group->region, "%s", region);
        }
        Group *group = &groups[*place - 1];
        int64_t units = strtoll(units_text, NULL, 10);
        group->count++;
        group->units += units;
        group->revenue += (double)units * strtod(price_text, NULL);
    }
    fclose(file);
    qsort(groups, places.count, sizeof *groups, by_revenue);
    for (size_t i = 0; i < places.count; i++) {
        printf("%s %" PRId64 " %" PRId64 " %.2f\n", groups[i].region, groups[i].count, groups[i].units, groups[i].revenue);
    }
}
