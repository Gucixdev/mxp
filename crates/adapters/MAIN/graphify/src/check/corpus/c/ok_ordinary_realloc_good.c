// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int *grow(int *a, size_t n) {
    int *t = realloc(a, n * sizeof(int));
    if (!t) {
        free(a);
        return NULL;
    }
    return t;
}
