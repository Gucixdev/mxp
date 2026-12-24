// expect: int-overflow
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

uint32_t grow(uint32_t a) {
    uint32_t big = UINT32_MAX;
    return big + a + 1;
}
