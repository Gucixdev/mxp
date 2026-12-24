// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

typedef struct sqlite3 sqlite3;
int sqlite3_exec(sqlite3 *db, const char *sql, void *cb, void *arg, char **err);
int main(int argc, char **argv) {
    sqlite3 *db = NULL;
    if (argc < 2) return 1;
    return sqlite3_exec(db, "SELECT * FROM users", NULL, NULL, NULL);
}
