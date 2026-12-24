// expect: none
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <stdint.h>
#include <unistd.h>

void run(void) {
    const char *d = getenv("DIR");
    if (!d) return;
    execl("/bin/rm", "rm", "-rf", d, (char *)NULL);
}
