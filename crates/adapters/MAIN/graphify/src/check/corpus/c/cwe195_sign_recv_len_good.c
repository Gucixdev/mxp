// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void fill(int fd, char *dst) {
    char tmp[64];
    int len = read(fd, tmp, sizeof(tmp));
    if (len < 0) {
        return;
    }
    memcpy(dst, tmp, len);
}
