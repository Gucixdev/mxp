// expect: mem-uaf
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

struct node { struct node *next; int v; };
void drop_all(struct node *n) {
    while (n) {
        free(n);
        n = n->next;
    }
}
