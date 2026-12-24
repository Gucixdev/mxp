// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void twice(void) {
    char *p = malloc(16);
    if (!p) return;
    free(p);
    p = NULL;
    free(p);
}
