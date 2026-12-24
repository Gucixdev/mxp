// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void after(void) {
    char *p = malloc(16);
    if (!p) return;
    p[0] = 'x';
    free(p);
}
