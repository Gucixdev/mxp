// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 2) return 1;
    return system("ls /tmp");
}
