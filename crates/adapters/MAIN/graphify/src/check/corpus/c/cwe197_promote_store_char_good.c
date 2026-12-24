// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

signed char step(void) {
    signed char c = 100;
    c = c + 1;
    return c;
}
