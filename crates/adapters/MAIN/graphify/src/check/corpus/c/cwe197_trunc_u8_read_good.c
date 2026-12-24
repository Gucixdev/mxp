// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

uint8_t low(const char *s) {
    long v = atol(s);
    if (v < 0 || v > 255) {
        return 0;
    }
    uint8_t b = (uint8_t)v;
    return b;
}
