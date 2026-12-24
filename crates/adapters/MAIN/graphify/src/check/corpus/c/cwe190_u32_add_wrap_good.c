// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

uint32_t grow(uint32_t a) {
    if (a > 100) {
        return 100;
    }
    uint32_t base = 1000;
    return base + a + 1;
}
