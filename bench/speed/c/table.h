// C has no map of its own, so this is the usual small one: from texts to whole numbers, FNV-1a, the next free place when one is taken,
// twice as large when it is half full. It keeps its own copy of each key.
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    char *key;
    uint64_t hash;
    int64_t value;
} Entry;

typedef struct {
    Entry *entries;
    size_t size, count;
} Table;

static uint64_t table_hash(const char *key) {
    uint64_t hash = 14695981039346656037u;
    for (; *key; key++) hash = (hash ^ (unsigned char)*key) * 1099511628211u;
    return hash;
}

static Entry *table_place(Entry *entries, size_t size, const char *key, uint64_t hash) {
    size_t i = hash & (size - 1);
    while (entries[i].key && (entries[i].hash != hash || strcmp(entries[i].key, key) != 0)) i = (i + 1) & (size - 1);
    return &entries[i];
}

// The value of a key. A new key begins with 0.
static int64_t *table_at(Table *table, const char *key) {
    if (table->count * 2 >= table->size) {
        size_t size = table->size ? table->size * 2 : 16;
        Entry *entries = calloc(size, sizeof *entries);
        if (!entries) abort();
        for (size_t i = 0; i < table->size; i++) {
            Entry old = table->entries[i];
            if (old.key) *table_place(entries, size, old.key, old.hash) = old;
        }
        free(table->entries);
        table->entries = entries;
        table->size = size;
    }
    uint64_t hash = table_hash(key);
    Entry *entry = table_place(table->entries, table->size, key, hash);
    if (!entry->key) {
        size_t length = strlen(key) + 1;
        entry->key = malloc(length);
        if (!entry->key) abort();
        memcpy(entry->key, key, length);
        entry->hash = hash;
        table->count++;
    }
    return &entry->value;
}
