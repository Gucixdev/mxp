// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void copy_in(char *dst, const char *src, const char *arg) {
    int n = atoi(arg);
    if (n < 0 || n > 64) {
        return;
    }
    memcpy(dst, src, n);
}
