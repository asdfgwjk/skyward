// Qcrild's binder threadpool is shrunk after it has started, and the NDK
// implementation turns that failure into a fatal abort. Log which libbinder
// copies the process got, and keep the zero-thread shrink from aborting it.
#include <dlfcn.h>
#include <link.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <pthread.h>
#include <stdatomic.h>
#include <sys/prctl.h>

static void line(const char *text) {
    ssize_t ignored = write(2, text, strlen(text));
    (void)ignored;
}

/*
 * A failing qcrild in this recovery disappears as SIGABRT with no visible
 * abort message: libc sends it to logd, which is not running here. Print
 * the assertion text and the stack offsets to stderr (the recovery log)
 * before the real abort, so the crash can be located in the installed
 * libqcrilNr without a logd or tombstoned.
 */
#include <stdarg.h>
#include <stdlib.h>
#include <dlfcn.h>
#ifndef RTLD_NEXT
#define RTLD_NEXT ((void *)-1L)
#endif

/* Bionic exposes these at API 33; qcrild runs against an Android 17 libc. */
extern int backtrace(void **buffer, int size);

static int aborting;

__attribute__((noreturn)) static void trace_abort(void) {
    if (aborting) {
        _exit(134);
    }
    aborting = 1;
    char name[32] = "?";
    (void)prctl(PR_GET_NAME, name, 0, 0, 0);
    char head[128];
    int head_len = snprintf(head, sizeof(head), "[qcril-trace] abort called; pid=%d comm=%s; stack:\n", (int)getpid(), name);
    if (head_len > 0) {
        ssize_t ignored = write(2, head, (size_t)head_len < sizeof(head) ? (size_t)head_len : sizeof(head) - 1);
        (void)ignored;
    }
    void *frames[40];
    int count = backtrace(frames, 40);
    char out[640];
    for (int i = 0; i < count; i++) {
        Dl_info info;
        if (dladdr(frames[i], &info) != 0 && info.dli_fname != NULL) {
            unsigned long off = (unsigned long)((char *)frames[i] - (char *)info.dli_fbase);
            int n = snprintf(out, sizeof(out), "[qcril-trace]   #%02d %s+0x%lx %s\n", i, info.dli_fname, off,
                             info.dli_sname != NULL ? info.dli_sname : "");
            if (n > 0) {
                ssize_t wrote = write(2, out, (size_t)n < sizeof(out) ? (size_t)n : sizeof(out) - 1);
                (void)wrote;
            }
        } else {
            int n = snprintf(out, sizeof(out), "[qcril-trace]   #%02d %p\n", i, frames[i]);
            if (n > 0) {
                ssize_t wrote = write(2, out, (size_t)n < sizeof(out) ? (size_t)n : sizeof(out) - 1);
                (void)wrote;
            }
        }
    }
    static void (*real_abort)(void) = NULL;
    if (real_abort == NULL) {
        real_abort = (void (*)(void))dlsym(RTLD_NEXT, "abort");
    }
    if (real_abort != NULL) {
        real_abort();
    }
    _exit(134);
}

__attribute__((noreturn)) void abort(void) {
    trace_abort();
}

__attribute__((noreturn)) void __android_log_assert(const char *cond, const char *tag, const char *fmt, ...) {
    char message[1024];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(message, sizeof(message), fmt, ap);
    va_end(ap);
    char out[1600];
    int n = snprintf(out, sizeof(out), "[qcril-trace] log_assert cond=%s tag=%s msg=%s\n", cond != NULL ? cond : "",
                     tag != NULL ? tag : "", message);
    if (n > 0) {
        ssize_t wrote = write(2, out, (size_t)n < sizeof(out) ? (size_t)n : sizeof(out) - 1);
        (void)wrote;
    }
    static void (*real)(const char *, const char *, const char *, ...) = NULL;
    if (real == NULL) {
        real = (void (*)(const char *, const char *, const char *, ...))dlsym(RTLD_NEXT, "__android_log_assert");
    }
    if (real != NULL) {
        real(cond, tag, "%s", message);
    }
    trace_abort();
}

__attribute__((noreturn)) void __assert2(const char *file, int line, const char *func, const char *expr) {
    char out[1024];
    int n = snprintf(out, sizeof(out), "[qcril-trace] assert2 %s:%d %s: %s\n", file != NULL ? file : "", line,
                     func != NULL ? func : "", expr != NULL ? expr : "");
    if (n > 0) {
        ssize_t wrote = write(2, out, (size_t)n < sizeof(out) ? (size_t)n : sizeof(out) - 1);
        (void)wrote;
    }
    trace_abort();
}

__attribute__((noreturn)) void __assert(const char *file, int line, const char *expr) {
    char out[1024];
    int n = snprintf(out, sizeof(out), "[qcril-trace] assert %s:%d: %s\n", file != NULL ? file : "", line,
                     expr != NULL ? expr : "");
    if (n > 0) {
        ssize_t wrote = write(2, out, (size_t)n < sizeof(out) ? (size_t)n : sizeof(out) - 1);
        (void)wrote;
    }
    trace_abort();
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
    if (threads <= 1) {
        snprintf(out, sizeof(out), "[qcril-trace] skipping threadpool shrink %u after start\n", threads);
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

/*
 * The recovery has no logd, so qcrild's DSI/data diagnostics vanish into
 * Android's log calls. Forward only the lines that describe a data setup,
 * PDN/profile lookup or DSI failure into the recovery log, without adding
 * a logd dependency. The real logger is intentionally not called: there
 * is no logd and calling it made no difference on the device.
 */
static int contains_ci(const char *haystack, const char *needle) {
    if (haystack == NULL || needle == NULL) return 0;
    size_t n = strlen(needle);
    if (n == 0) return 1;
    for (const char *p = haystack; *p != '\0'; ++p) {
        size_t i = 0;
        while (i < n && p[i] != '\0') {
            char a = p[i];
            char b = needle[i];
            if (a >= 'A' && a <= 'Z') a = (char)(a - 'A' + 'a');
            if (b >= 'A' && b <= 'Z') b = (char)(b - 'A' + 'a');
            if (a != b) break;
            ++i;
        }
        if (i == n) return 1;
    }
    return 0;
}

static int data_log_interesting(const char *tag, const char *message) {
    static const char *keys[] = {
        "dsi", "qdi", "wds", "qmi", "pdn", "apn", "profile", "setup", "cause",
        "call end", "callmanager", "fail", "error", "dnn", "bearer", "transport",
    };
    for (size_t i = 0; i < sizeof(keys) / sizeof(keys[0]); ++i) {
        if (contains_ci(tag, keys[i]) || contains_ci(message, keys[i])) return 1;
    }
    return 0;
}

static void data_log_line(const char *tag, const char *message) {
    if (!data_log_interesting(tag, message)) return;
    char out[4096];
    int n = snprintf(out, sizeof(out), "[qcril-android] %s: %s\n", tag != NULL ? tag : "",
                     message != NULL ? message : "");
    if (n > 0) {
        ssize_t ignored = write(2, out, (size_t)n < sizeof(out) ? (size_t)n : sizeof(out) - 1);
        (void)ignored;
    }
}

int __android_log_print(int prio, const char *tag, const char *fmt, ...) {
    (void)prio;
    if (fmt == NULL) return 0;
    char message[2048];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(message, sizeof(message), fmt, ap);
    va_end(ap);
    data_log_line(tag, message);
    return 0;
}

int __android_log_vprint(int prio, const char *tag, const char *fmt, va_list ap) {
    (void)prio;
    if (fmt == NULL) return 0;
    char message[2048];
    vsnprintf(message, sizeof(message), fmt, ap);
    data_log_line(tag, message);
    return 0;
}

int __android_log_write(int prio, const char *tag, const char *text) {
    (void)prio;
    data_log_line(tag, text);
    return 0;
}

int __android_log_buf_write(int bufid, int prio, const char *tag, const char *text) {
    (void)bufid;
    (void)prio;
    data_log_line(tag, text);
    return 0;
}


/*
 * qcrild's DSI library accepts dsi_init_ex() with a completion callback but
 * never invokes it in this recovery: CallManager stays in "DSI init not yet
 * completed" (state 2) and every setupDataCall gets OEM cause 4100. Hook the
 * entry point so the callback still runs. A real callback is used whenever
 * it arrives; otherwise a detached helper calls it after a short grace
 * period. This only makes qcrild's existing DSI callback fire; it does not
 * invent a data call or bypass profile/access validation.
 */
struct DsiInitHook {
    void (*callback)(void *);
    atomic_int called;
};

static void dsi_hook_callback(void *user) {
    struct DsiInitHook *hook = (struct DsiInitHook *)user;
    if (hook == NULL) return;
    if (atomic_exchange(&hook->called, 1) == 0 && hook->callback != NULL) {
        hook->callback(NULL);
    }
}

static void *dsi_hook_fallback(void *user) {
    struct DsiInitHook *hook = (struct DsiInitHook *)user;
    sleep(3);
    if (hook == NULL) return NULL;
    if (atomic_load(&hook->called) == 0) {
        line("[qcril-dsi] forcing the DSI init callback after real init did not call it\n");
        if (atomic_exchange(&hook->called, 1) == 0 && hook->callback != NULL) {
            hook->callback(NULL);
        }
    }
    return NULL;
}

typedef int (*dsi_init_ex_fn)(int, void (*)(void *), void *);

int dsi_init_ex(int instance, void (*callback)(void *), void *user_data) {
    static dsi_init_ex_fn real = NULL;
    if (real == NULL) {
        real = (dsi_init_ex_fn)dlsym(RTLD_NEXT, "dsi_init_ex");
    }
    if (real == NULL) {
        line("[qcril-dsi] could not find the real dsi_init_ex\n");
        return -1;
    }
    /* Turn on libdsi's own log mask so the data-call failure can be read. */
    void *mask = dlsym(RTLD_DEFAULT, "ds_log_mask");
    if (mask != NULL) {
        *(int *)mask = 0x7fffffff;
    }
    if (callback == NULL) {
        return real(instance, callback, user_data);
    }
    struct DsiInitHook *hook = (struct DsiInitHook *)calloc(1, sizeof(*hook));
    if (hook == NULL) {
        return real(instance, callback, user_data);
    }
    hook->callback = callback;
    atomic_init(&hook->called, 0);
    int rc = real(instance, dsi_hook_callback, hook);
    if (rc != 0) {
        free(hook);
        return rc;
    }
    pthread_t thread;
    if (pthread_create(&thread, NULL, dsi_hook_fallback, hook) == 0) {
        pthread_detach(thread);
    } else {
        line("[qcril-dsi] could not start the DSI callback fallback\n");
    }
    return rc;
}
