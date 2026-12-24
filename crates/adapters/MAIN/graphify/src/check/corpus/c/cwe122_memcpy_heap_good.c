// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void cp(const char *src) {
    char *p = malloc(10);
    if (!p) return;
    memcpy(p, src, 10);
    free(p);
}
