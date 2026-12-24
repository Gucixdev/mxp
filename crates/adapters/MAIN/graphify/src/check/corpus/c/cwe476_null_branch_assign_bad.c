// expect: mem-null-deref
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

struct item { int v; };
int get(struct item *a, int c) {
    struct item *p = NULL;
    if (c) {
        p = a;
    }
    return p->v;
}
