// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int down(void) {
    int data = INT_MIN;
    if (data > INT_MIN) {
        data--;
    }
    return data;
}
