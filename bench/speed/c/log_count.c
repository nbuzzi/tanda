#include <stdio.h>
#include <string.h>

int main(void) {
    FILE *file = fopen("app.log", "rb");
    if (!file) {
        perror("app.log");
        return 1;
    }
    char line[4096];
    int count = 0;
    while (fgets(line, sizeof line, file)) {
        if (strstr(line, " ERROR ")) count++;
    }
    fclose(file);
    printf("%d\n", count);
}
