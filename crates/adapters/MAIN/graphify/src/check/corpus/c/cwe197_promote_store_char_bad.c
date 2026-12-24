// expect: int-trunc
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

signed char step(void) {
    signed char c = 127;
    c = c + 1;
    return c;
}
