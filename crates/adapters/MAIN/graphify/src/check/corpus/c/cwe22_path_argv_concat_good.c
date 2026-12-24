// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int main(int argc, char **argv) {
    char path[256];
    if (argc < 2) return 1;
    snprintf(path, sizeof(path), "/var/data/%s", basename(argv[1]));
    FILE *f = fopen(path, "r");
    if (f) fclose(f);
    return 0;
}
