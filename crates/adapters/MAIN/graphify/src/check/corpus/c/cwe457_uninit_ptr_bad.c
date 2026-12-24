// expect: mem-uninit
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void fill(void) {
    char *p;
    *p = 'a';
}
