// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int load(const char *path) {
    int rc = -1;
    char *buf = malloc(128);
    FILE *f = NULL;
    if (!buf) goto out;
    f = fopen(path, "r");
    if (!f) goto out;
    if (fgets(buf, 128, f)) rc = 0;
out:
    if (f) fclose(f);
    free(buf);
    return rc;
}
