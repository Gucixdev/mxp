// expect: idx-oob
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void put(void) {
    char buf[10];
    buf[10] = 'a';
}
