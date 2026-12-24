// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

static char *make(void) {
    return malloc(32);
}
void use(void) {
    char *p = make();
    if (!p) return;
    p[0] = 1;
    free(p);
}
