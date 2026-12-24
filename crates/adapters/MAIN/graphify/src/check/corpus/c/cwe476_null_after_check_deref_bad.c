// expect: mem-null-deref
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

struct item { int v; };
int get(struct item *p) {
    if (p == NULL) {
        p->v = 0;
    }
    return 1;
}
