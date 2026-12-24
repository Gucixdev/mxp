// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void drop(void) {
    char *buf = malloc(16);
    if (!buf) return;
    buf[0] = 0;
    free(buf);
}
