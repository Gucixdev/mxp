// expect: mem-overflow
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void cp(const char *s, const char *src) {
    char dst[16];
    unsigned int n = (unsigned int)atoi(s);
    memcpy(dst, src, n);
    puts(dst);
}
