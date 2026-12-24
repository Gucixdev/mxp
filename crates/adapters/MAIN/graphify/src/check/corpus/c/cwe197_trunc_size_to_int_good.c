// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int count_of(const char *s) {
    size_t n = strlen(s);
    if (n > 1000) {
        n = 1000;
    }
    int c = (int)n;
    return c;
}
