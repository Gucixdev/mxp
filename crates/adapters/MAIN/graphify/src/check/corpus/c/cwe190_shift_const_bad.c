// expect: int-shift
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int big(void) {
    int one = 1;
    return one << 32;
}
