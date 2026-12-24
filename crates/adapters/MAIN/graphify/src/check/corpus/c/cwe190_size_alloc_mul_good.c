// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int *make(int argc, char **argv) {
    unsigned int n = (unsigned int)atoi(argv[1]);
    if (n > 1000) {
        return NULL;
    }
    int *p = malloc(n * sizeof(int));
    return p;
}
