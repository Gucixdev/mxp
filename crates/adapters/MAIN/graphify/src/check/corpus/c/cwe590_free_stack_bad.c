// expect: mem-free-nonheap
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void drop(void) {
    char buf[16];
    buf[0] = 0;
    free(buf);
}
