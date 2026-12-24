// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void put(void) {
    char *p = malloc(10);
    if (!p) return;
    p[9] = 'a';
    free(p);
}
