// expect: int-trunc
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

short narrow(void) {
    int big = 70000;
    short s = (short)big;
    return s;
}
