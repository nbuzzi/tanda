#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

#define COUNT 1000000

static int compare(const void *a, const void *b) {
    int64_t x = *(const int64_t *)a, y = *(const int64_t *)b;
    return (x > y) - (x < y);
}

int main(void) {
    int64_t *numbers = malloc(COUNT * sizeof *numbers);
    if (!numbers) return 1;
    for (int64_t i = 0; i < COUNT; i++) numbers[i] = i * i % 1000003 * 617 % 999983;
    qsort(numbers, COUNT, sizeof *numbers, compare);
    printf("%" PRId64 " %" PRId64 " %" PRId64 "\n", numbers[0], numbers[500000], numbers[COUNT - 1]);
}
