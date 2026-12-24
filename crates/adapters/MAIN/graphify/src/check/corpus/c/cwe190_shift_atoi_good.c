// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

unsigned int mask(const char *s) {
    int n = atoi(s);
    if (n < 0 || n > 31) {
        return 0;
    }
    return 1u << n;
}
