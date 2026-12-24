// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void show(char *out) {
    char *p = malloc(16);
    if (!p) return;
    strcpy(p, "hi");
    strcpy(out, p);
    free(p);
}
