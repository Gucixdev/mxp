// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int ratio(int a, int b) {
    if (b == 0) return 0;
    return a / b;
}
int pct(unsigned int part, unsigned int whole) {
    return whole ? (int)(part * 100u / whole) : 0;
}
