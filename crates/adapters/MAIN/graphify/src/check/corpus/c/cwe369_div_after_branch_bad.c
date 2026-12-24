// expect: div-zero
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int avg(int total, int count) {
    if (count < 0) {
        return 0;
    }
    return total / count;
}
