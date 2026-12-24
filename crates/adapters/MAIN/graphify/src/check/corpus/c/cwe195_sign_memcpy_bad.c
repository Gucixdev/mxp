// expect: int-sign
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void copy_in(char *dst, const char *src, const char *arg) {
    int n = atoi(arg);
    memcpy(dst, src, n);
}
