// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int share(const char *s) {
    int d = atoi(s);
    if (d == 0) {
        return 0;
    }
    return 100 / d;
}
