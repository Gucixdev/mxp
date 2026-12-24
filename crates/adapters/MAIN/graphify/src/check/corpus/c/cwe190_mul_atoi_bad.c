// expect: int-overflow
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int cost(const char *s) {
    int n = atoi(s);
    int total = n * 100000;
    return total;
}
