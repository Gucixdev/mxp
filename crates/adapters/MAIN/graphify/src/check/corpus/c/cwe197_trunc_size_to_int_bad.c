// expect: int-trunc
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int count_of(const char *s) {
    size_t n = strlen(s) + 4294967296ul;
    int c = (int)n;
    return c;
}
