// expect: mem-stack-escape
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

char *label(void) {
    char buf[16];
    strcpy(buf, "label");
    return buf;
}
