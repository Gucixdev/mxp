// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int cost(const char *s) {
    int n = atoi(s);
    if (n < 0 || n > 1000) {
        return -1;
    }
    return n * 100000;
}
