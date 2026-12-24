// expect: idx-oob
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void put(void) {
    char *p = malloc(10);
    if (!p) return;
    p[10] = 'a';
    free(p);
}
