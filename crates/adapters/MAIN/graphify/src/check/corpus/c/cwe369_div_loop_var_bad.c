// expect: div-zero
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int sum_inv(void) {
    int s = 0;
    for (int i = 0; i < 5; i++) {
        s += 100 / i;
    }
    return s;
}
