#include <dirent.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

#include "file.h"

static const char OLD[] = "fetchUser", NEW[] = "loadUser";

// The new name is not longer than the old one, so the text can be changed in its place.
static int rename_in(const char *path) {
    char *text = read_file(path), *from = text, *to = text, *found = strstr(text, OLD);
    int changed = found != NULL;
    if (changed) {
        for (; found; found = strstr(from, OLD)) {
            size_t before = (size_t)(found - from);
            memmove(to, from, before);
            memcpy(to + before, NEW, sizeof NEW - 1);
            to += before + sizeof NEW - 1;
            from = found + sizeof OLD - 1;
        }
        size_t rest = strlen(from);
        memmove(to, from, rest);
        to += rest;
        FILE *file = fopen(path, "wb");
        if (!file || fwrite(text, 1, (size_t)(to - text), file) != (size_t)(to - text) || fclose(file) != 0) {
            perror(path);
            exit(1);
        }
    }
    free(text);
    return changed;
}

static int rename_all(const char *folder) {
    DIR *dir = opendir(folder);
    if (!dir) {
        perror(folder);
        exit(1);
    }
    int changed = 0;
    for (struct dirent *entry; (entry = readdir(dir));) {
        if (strcmp(entry->d_name, ".") == 0 || strcmp(entry->d_name, "..") == 0) continue;
        char path[4096];
        snprintf(path, sizeof path, "%s/%s", folder, entry->d_name);
        struct stat info;
        if (stat(path, &info) != 0) continue;
        const char *ending = strrchr(entry->d_name, '.');
        if (S_ISDIR(info.st_mode)) changed += rename_all(path);
        else if (ending && strcmp(ending, ".js") == 0) changed += rename_in(path);
    }
    closedir(dir);
    return changed;
}

int main(void) {
    printf("%d\n", rename_all("tree"));
}
