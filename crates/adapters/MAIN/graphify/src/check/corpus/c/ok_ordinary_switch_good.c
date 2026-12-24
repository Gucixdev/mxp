// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int score(int c) {
    int r;
    switch (c) {
    case 0: r = 1; break;
    case 1: r = 5; break;
    default: r = 9; break;
    }
    return r * 2;
}
