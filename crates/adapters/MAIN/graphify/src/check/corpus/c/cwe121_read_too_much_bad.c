// expect: mem-overflow
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int get(int fd) {
    char buf[10];
    int n = read(fd, buf, 100);
    return n;
}
