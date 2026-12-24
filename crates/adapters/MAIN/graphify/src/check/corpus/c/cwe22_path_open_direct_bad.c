// expect: taint-path
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int get(void) {
    char *p = getenv("FILE");
    if (!p) return -1;
    return open(p, 0);
}
