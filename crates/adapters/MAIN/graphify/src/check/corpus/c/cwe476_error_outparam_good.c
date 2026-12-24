// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

typedef struct { int code; char *message; } GError;
void *make(int f, GError **error);

int report(int f) {
    GError *error = NULL;
    void *a = make(f, &error);
    if (!a)
        return error->message[0];
    return 0;
}
