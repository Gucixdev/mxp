// expect: div-zero
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int wrap(int x) {
    int n = 0;
    return x % n;
}
