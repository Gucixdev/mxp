// expect: mem-uninit
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int last(int n) {
    int r;
    for (int i = 0; i < n; i++) {
        r = i;
    }
    return r;
}
