// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

int look(const char *s) {
    int tab[10] = {0};
    int i = atoi(s);
    if (i < 0 || i >= 10) {
        return -1;
    }
    return tab[i];
}
