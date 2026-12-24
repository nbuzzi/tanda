#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

static int steps(double cr, double ci) {
    double r = 0, i = 0;
    for (int n = 0; n < 100; n++) {
        double rr = r * r, ii = i * i;
        if (rr + ii > 4) return n;
        i = 2 * r * i + ci;
        r = rr - ii + cr;
    }
    return 100;
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    int size = atoi(argv[1]);
    int64_t total = 0;
    for (int y = 0; y < size; y++) {
        for (int x = 0; x < size; x++) total += steps(3.0 * x / size - 2, 2.0 * y / size - 1);
    }
    printf("%" PRId64 "\n", total);
}
