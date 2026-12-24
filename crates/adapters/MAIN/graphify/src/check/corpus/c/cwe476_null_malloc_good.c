// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void init(void) {
    char *p = malloc(10);
    if (p == NULL) return;
    p[0] = 'a';
    free(p);
}
