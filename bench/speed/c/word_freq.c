#include <ctype.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "file.h"
#include "table.h"

static int by_count(const void *a, const void *b) {
    const Entry *x = a, *y = b;
    if (x->value != y->value) return x->value < y->value ? 1 : -1;
    return strcmp(x->key, y->key);
}

int main(void) {
    // `tolower` knows only ASCII, and this text has nothing else. The other languages do it for all of Unicode.
    char *text = read_file("book.txt");
    for (char *c = text; *c; c++) *c = (char)tolower((unsigned char)*c);
    Table count = {0};
    for (char *word = strtok(text, " \t\r\n"); word; word = strtok(NULL, " \t\r\n")) ++*table_at(&count, word);

    Entry *words = checked(malloc((count.count + 1) * sizeof *words));
    size_t n = 0;
    for (size_t i = 0; i < count.size; i++) {
        if (count.entries[i].key) words[n++] = count.entries[i];
    }
    qsort(words, n, sizeof *words, by_count);
    for (size_t i = 0; i < n && i < 20; i++) printf("%s %" PRId64 "\n", words[i].key, words[i].value);
}
