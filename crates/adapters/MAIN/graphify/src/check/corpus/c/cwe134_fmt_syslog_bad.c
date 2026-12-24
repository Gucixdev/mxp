// expect: taint-format
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void note(void) {
    char *msg = getenv("MSG");
    if (!msg) return;
    fprintf(stderr, msg);
}
