// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

struct node { struct node *next; int v; };
struct node *push(struct node *head, int v) {
    struct node *n = malloc(sizeof(*n));
    if (!n) return head;
    n->v = v;
    n->next = head;
    return n;
}
void free_list(struct node *n) {
    while (n) {
        struct node *next = n->next;
        free(n);
        n = next;
    }
}
