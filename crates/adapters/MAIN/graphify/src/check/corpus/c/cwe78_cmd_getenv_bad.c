// expect: taint-command
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void run(void) {
    const char *d = getenv("DIR");
    char cmd[200];
    if (!d) return;
    sprintf(cmd, "rm -rf %s", d);
    system(cmd);
}
