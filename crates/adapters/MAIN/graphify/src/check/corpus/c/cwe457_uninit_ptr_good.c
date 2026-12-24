// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void fill(void) {
    char buf[4];
    char *p = buf;
    *p = 'a';
}
