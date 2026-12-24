// expect: mem-null-deref
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int first(const char *path) {
    char line[64];
    FILE *f = fopen(path, "r");
    fgets(line, sizeof(line), f);
    fclose(f);
    return line[0];
}
