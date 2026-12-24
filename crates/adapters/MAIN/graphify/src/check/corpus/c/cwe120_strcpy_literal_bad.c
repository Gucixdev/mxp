// expect: mem-overflow
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void name(void) {
    char buf[8];
    strcpy(buf, "this string is too long");
    puts(buf);
}
