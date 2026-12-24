// expect: idx-oob
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void zero(void) {
    char buf[10];
    for (int i = 0; i <= 10; i++) {
        buf[i] = 0;
    }
}
