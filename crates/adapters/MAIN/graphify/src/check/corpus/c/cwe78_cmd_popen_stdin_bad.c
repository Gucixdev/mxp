// expect: taint-command
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void run(void) {
    char line[64];
    if (!fgets(line, sizeof(line), stdin)) return;
    FILE *p = popen(line, "r");
    if (p) pclose(p);
}
