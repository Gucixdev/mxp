// expect: mem-overflow
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void cp(void) {
    char dst[10];
    char src[20] = {0};
    memcpy(dst, src, sizeof(src));
}
