// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

long total(const int *a, size_t n) {
    long s = 0;
    for (size_t i = 0; i < n; i++) {
        s += a[i];
    }
    return s;
}
