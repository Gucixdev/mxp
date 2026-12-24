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
void once(void) {
    char *p = malloc(16);
    if (!p) return;
    release(p);
}
