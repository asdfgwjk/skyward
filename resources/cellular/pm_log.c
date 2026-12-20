// The recovery's log is the only place a vendor program's messages can be
// read here: logd is not running, and the vendor log library may not be able
// to fall back to the kernel log. Send these messages to stderr, which the
// caller has already pointed at the recovery log.
#include <stdarg.h>
#include <stdio.h>
#include <unistd.h>

static void emit(const char *tag, const char *message) {
    char line[1280];
    int total = snprintf(line, sizeof(line), "[pm-log:%s] %s\n", tag ? tag : "", message);
    if (total > 0) {
        size_t size = (size_t)total < sizeof(line) ? (size_t)total : sizeof(line) - 1;
        ssize_t ignored = write(2, line, size);
        (void)ignored;
    }
}

int __android_log_print(int prio, const char *tag, const char *fmt, ...) {
    (void)prio;
    char message[1024];
    va_list ap;
    va_start(ap, fmt);
    int length = vsnprintf(message, sizeof(message), fmt, ap);
    va_end(ap);
    if (length >= 0) {
        emit(tag, message);
    }
    return 0;
}

int __android_log_write(int prio, const char *tag, const char *text) {
    (void)prio;
    emit(tag, text);
    return 0;
}
