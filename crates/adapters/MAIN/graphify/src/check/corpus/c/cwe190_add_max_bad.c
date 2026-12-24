// expect: int-overflow
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int bump(void) {
    int data = INT_MAX;
    int result = data + 1;
    return result;
}
