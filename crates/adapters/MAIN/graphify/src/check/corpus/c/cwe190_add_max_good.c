// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int bump(void) {
    int data = INT_MAX;
    if (data < INT_MAX) {
        return data + 1;
    }
    return data;
}
