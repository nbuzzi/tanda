#include <stdio.h>
#include <stdlib.h>

int main(void) {
    size_t length = 0, size = 1024;
    char *text = malloc(size);
    if (!text) return 1;
    for (int i = 0; i < 1000000; i++) {
        if (size - length < 64) {
            text = realloc(text, size *= 2);
            if (!text) return 1;
        }
        length += (size_t)snprintf(text + length, size - length, "%sitem %d: %d", i ? "\n" : "", i, i * 3);
    }
    printf("%zu %s\n", length, text + length - 12);
}
