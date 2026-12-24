// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int main(int argc, char **argv) {
    char buf[16];
    if (argc < 2) return 1;
    snprintf(buf, sizeof(buf), "%s", argv[1]);
    puts(buf);
    return 0;
}
