// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int trace(int m[4][4]) {
    int t = 0;
    for (int i = 0; i < 4; i++) {
        t += m[i][i];
    }
    return t;
}
