// expect: mem-uninit
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int pick(int c) {
    int x;
    if (c) {
        x = 1;
    }
    return x + 1;
}
