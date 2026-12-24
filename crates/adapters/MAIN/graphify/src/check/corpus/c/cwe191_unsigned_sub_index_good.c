// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

char pick(const char *s) {
    char buf[16] = {0};
    size_t len = strlen(s);
    if (len > 15) {
        len = 15;
    }
    if (len < 5) {
        return 0;
    }
    size_t d = len - 5;
    return buf[d];
}
