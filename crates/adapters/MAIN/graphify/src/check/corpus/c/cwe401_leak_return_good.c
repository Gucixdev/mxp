// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int work(void) {
    char *p = malloc(32);
    if (!p) return -1;
    p[0] = 1;
    free(p);
    return 0;
}
