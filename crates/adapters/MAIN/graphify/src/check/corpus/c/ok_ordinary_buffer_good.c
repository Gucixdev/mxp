// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int fill(char *out, size_t cap, const char *in) {
    size_t n = strlen(in);
    if (n >= cap) {
        return -1;
    }
    memcpy(out, in, n + 1);
    return (int)n;
}
