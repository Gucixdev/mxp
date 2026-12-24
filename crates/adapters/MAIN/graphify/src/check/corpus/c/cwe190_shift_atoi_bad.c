// expect: int-shift
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

unsigned int mask(const char *s) {
    int n = atoi(s);
    return 1u << n;
}
