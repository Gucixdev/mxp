// expect: int-sign
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

unsigned int conv(void) {
    int x = -5;
    unsigned int u = (unsigned int)x;
    return u;
}
