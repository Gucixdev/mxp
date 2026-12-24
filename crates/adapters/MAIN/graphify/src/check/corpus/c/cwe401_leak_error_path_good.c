// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int load(int fail) {
    char *p = malloc(32);
    if (!p) return -1;
    if (fail) {
        free(p);
        return -2;
    }
    free(p);
    return 0;
}
