// expect: int-underflow
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

unsigned int left(void) {
    unsigned int count = 0;
    count = count - 1;
    return count;
}
