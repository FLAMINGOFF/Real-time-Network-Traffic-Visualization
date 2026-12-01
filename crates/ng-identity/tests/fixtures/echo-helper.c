// A plain, unprivileged test executable for live code-signing identity checks.
#include <unistd.h>

int main(void) {
    char buffer[32];
    ssize_t length;
    while ((length = read(STDIN_FILENO, buffer, sizeof(buffer))) > 0) {
        if (write(STDOUT_FILENO, buffer, (size_t)length) != length) return 1;
    }
    return length < 0;
}
