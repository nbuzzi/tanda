// The JSON is read with cJSON. C has no usual CSV reader, and splitting at the commas is enough for this file.
#include <cjson/cJSON.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "file.h"
#include "table.h"

typedef struct {
    int64_t id;
    const char *country;
} Customer;

static int by_id(const void *a, const void *b) {
    int64_t x = ((const Customer *)a)->id, y = ((const Customer *)b)->id;
    return (x > y) - (x < y);
}

static int by_key(const void *a, const void *b) {
    return strcmp(((const Entry *)a)->key, ((const Entry *)b)->key);
}

int main(void) {
    char *text = read_file("customers.json");
    cJSON *list = cJSON_Parse(text);
    free(text);
    size_t count = 0;
    Customer *customers = checked(malloc(((size_t)cJSON_GetArraySize(list) + 1) * sizeof *customers));
    const cJSON *item;
    cJSON_ArrayForEach(item, list) {
        const cJSON *id = cJSON_GetObjectItemCaseSensitive(item, "id"), *country = cJSON_GetObjectItemCaseSensitive(item, "country");
        if (!cJSON_IsNumber(id) || !cJSON_IsString(country)) {
            fputs("a customer is not complete\n", stderr);
            return 1;
        }
        customers[count++] = (Customer){(int64_t)id->valuedouble, country->valuestring};
    }
    qsort(customers, count, sizeof *customers, by_id);

    FILE *file = fopen("orders.csv", "rb");
    if (!file) {
        perror("orders.csv");
        return 1;
    }
    Table totals = {0};
    int64_t unknown = 0;
    char line[1024];
    if (!fgets(line, sizeof line, file)) return 1;  // the names of the columns
    while (fgets(line, sizeof line, file)) {
        strtok(line, ",");
        const char *customer = strtok(NULL, ","), *cents = strtok(NULL, ",");
        if (!cents) {
            fputs("a row is too short\n", stderr);
            return 1;
        }
        Customer wanted = {strtoll(customer, NULL, 10), NULL};
        const Customer *found = bsearch(&wanted, customers, count, sizeof *customers, by_id);
        if (found) *table_at(&totals, found->country) += strtoll(cents, NULL, 10);
        else unknown++;
    }
    fclose(file);

    Entry *rows = checked(malloc((totals.count + 1) * sizeof *rows));
    size_t n = 0;
    for (size_t i = 0; i < totals.size; i++) {
        if (totals.entries[i].key) rows[n++] = totals.entries[i];
    }
    qsort(rows, n, sizeof *rows, by_key);
    for (size_t i = 0; i < n; i++) printf("%s %" PRId64 "\n", rows[i].key, rows[i].value);
    printf("unknown %" PRId64 "\n", unknown);
}
