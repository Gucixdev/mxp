// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void cut(char *s) {
    char *c = strchr(s, ':');
    if (c) {
        *c = 0;
    }
}
