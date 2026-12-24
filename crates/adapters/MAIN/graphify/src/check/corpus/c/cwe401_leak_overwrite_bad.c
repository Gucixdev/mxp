// expect: mem-leak
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void swap_buf(void) {
    char *p = malloc(8);
    if (!p) return;
    p = malloc(16);
    if (!p) return;
    free(p);
}
