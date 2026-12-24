// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int fill(const char *s, unsigned char *out, unsigned long n);

int valid(const char *s) {
    unsigned char buf[NM_LEN_MAX];
    if (!fill(s, buf, sizeof(buf)))
        return 0;
    return 1;
}
