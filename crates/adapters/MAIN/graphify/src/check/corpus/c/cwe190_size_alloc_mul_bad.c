// expect: int-size-wrap
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int *make(int argc, char **argv) {
    unsigned int n = (unsigned int)atoi(argv[1]);
    unsigned int bytes = n * 4000000000u;
    int *p = malloc(bytes);
    return p;
}
