// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

static void release(char *p) {
    free(p);
}
int peek(void) {
    char *p = malloc(16);
    if (!p) return 0;
    p[0] = 1;
    int r = p[0];
    release(p);
    return r;
}
