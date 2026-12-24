// expect: taint-command
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int main(int argc, char **argv) {
    char cmd[128];
    if (argc < 2) return 1;
    snprintf(cmd, sizeof(cmd), "ls %s", argv[1]);
    return system(cmd);
}
