#include <cjson/cJSON.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "file.h"

int main(void) {
    char *text = read_file("users.json");
    cJSON *users = cJSON_Parse(text);
    free(text);
    cJSON *user;
    cJSON_ArrayForEach(user, users) {
        const cJSON *score = cJSON_GetObjectItemCaseSensitive(user, "score");
        if (!cJSON_IsNumber(score)) {
            fputs("score is not a number\n", stderr);
            return 1;
        }
        if (score->valueint < 10) cJSON_ReplaceItemInObjectCaseSensitive(user, "active", cJSON_CreateFalse());
        cJSON_AddTrueToObject(user, "checked");
    }
    char *out = checked(cJSON_PrintUnformatted(users));
    FILE *file = fopen("out.json", "wb");
    if (!file || fputs(out, file) < 0 || fclose(file) != 0) {
        perror("out.json");
        return 1;
    }
    printf("%d\n", cJSON_GetArraySize(users));
}
