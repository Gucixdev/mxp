// expect: taint-format
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void echo(void) {
    char line[100];
    if (fgets(line, sizeof(line), stdin)) {
        printf(line);
    }
}
