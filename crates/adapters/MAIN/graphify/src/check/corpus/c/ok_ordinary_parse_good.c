// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int parse_port(const char *s) {
    long v = strtol(s, NULL, 10);
    if (v < 1 || v > 65535) {
        return -1;
    }
    return (int)v;
}
