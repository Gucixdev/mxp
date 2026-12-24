// expect: mem-double-free
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void maybe(int c) {
    char *p = malloc(16);
    if (!p) return;
    if (c) {
        free(p);
    }
    free(p);
}
