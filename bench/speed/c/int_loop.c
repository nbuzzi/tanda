#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    int64_t steps = atoll(argv[1]), x = 42, even = 0;
    for (int64_t i = 0; i < steps; i++) {
        x = x * 16807 % 2147483647;
        if (x % 2 == 0) even++;
    }
    printf("%" PRId64 " %" PRId64 "\n", x, even);
}
