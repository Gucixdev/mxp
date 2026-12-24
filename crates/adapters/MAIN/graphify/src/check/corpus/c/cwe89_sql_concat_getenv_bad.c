// expect: taint-sql
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

typedef struct sqlite3 sqlite3;
int sqlite3_exec(sqlite3 *db, const char *sql, void *cb, void *arg, char **err);
int find(sqlite3 *db) {
    char q[256];
    char *name = getenv("USER_NAME");
    if (!name) return -1;
    strcpy(q, "DELETE FROM t WHERE n = ");
    strcat(q, name);
    return sqlite3_exec(db, q, NULL, NULL, NULL);
}
