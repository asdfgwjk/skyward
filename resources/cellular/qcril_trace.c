// Qcrild's binder threadpool is shrunk after it has started, and the NDK
// implementation turns that failure into a fatal abort. Log which libbinder
// copies the process got, and keep the zero-thread shrink from aborting it.
#include <dlfcn.h>
#include <link.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static void line(const char *text) {
    ssize_t ignored = write(2, text, strlen(text));
    (void)ignored;
}

static int show_binders(struct dl_phdr_info *info, size_t size, void *data) {
    (void)size;
    (void)data;
    if (info->dlpi_name && strstr(info->dlpi_name, "libbinder") != NULL) {
        char out[512];
        snprintf(out, sizeof(out), "[qcril-trace] binder lib: %s\n", info->dlpi_name);
        line(out);
    }
    return 0;
}

__attribute__((constructor)) static void qcril_trace_loaded(void) {
    line("[qcril-trace] loaded\n");
    dl_iterate_phdr(show_binders, NULL);
}

typedef void (*set_pool_fn)(uint32_t);
typedef void (*start_pool_fn)(void);

void ABinderProcess_setThreadPoolMaxThreadCount(uint32_t threads) {
    char out[160];
    if (threads == 0) {
        snprintf(out, sizeof(out), "[qcril-trace] skipping threadpool shrink 0 (it had already started)\n");
        line(out);
        return;
    }
    snprintf(out, sizeof(out), "[qcril-trace] setThreadPoolMaxThreadCount(%u)\n", threads);
    line(out);
    static set_pool_fn real = NULL;
    if (real == NULL) {
        real = (set_pool_fn)dlsym(RTLD_NEXT, "ABinderProcess_setThreadPoolMaxThreadCount");
    }
    if (real != NULL) {
        real(threads);
    } else {
        line("[qcril-trace] could not find the real setThreadPoolMaxThreadCount\n");
    }
}

void ABinderProcess_startThreadPool(void) {
    line("[qcril-trace] startThreadPool\n");
    static start_pool_fn real = NULL;
    if (real == NULL) {
        real = (start_pool_fn)dlsym(RTLD_NEXT, "ABinderProcess_startThreadPool");
    }
    if (real != NULL) {
        real();
    } else {
        line("[qcril-trace] could not find the real startThreadPool\n");
    }
}
