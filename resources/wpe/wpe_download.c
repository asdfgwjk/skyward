// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Download bridge for the prebuilt WPE launcher.
//
// The launcher in the pinned PD2031 runtime was built without a handler for
// WebKitNetworkSession's download-started signal. Its source is not part of
// this tree, so the launcher binary is not rebuilt here: this library is
// loaded with LD_PRELOAD and adds that handler in the launcher process. The
// browser's Rust side reads the events from the launcher's event FIFO.
//
// Download events (WPE_EVENT_FIFO, tab-separated, text percent-encoded):
//
//   DOWNLOAD  <id>  <state>  <percent>  <total_kib>  <got_kib>  <name>  <path>  <error>
//
// <state> is started, progress, finished, failed or cancelled.
//
// Commands (WPE_DOWNLOAD_CMD_FIFO, one line each):
//
//   DOWNLOAD_CANCEL  <id>
//
// The constructor only copies environment strings and does nothing else.
// WebKit and GLib symbols are resolved at the first network-session access,
// so this object has no WebKit or GLib link dependency and is inert in
// WebKit's helper processes.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <signal.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <time.h>
#include <unistd.h>

#define MAX_DIR 256
#define MAX_BASE 96
#define MAX_NAME 128
#define MAX_PATH 512
#define MAX_ERROR 256
#define MAX_COMMAND 256
#define EVENT_LINE 4096

/* GLib and WebKit are resolved at run time.  These are the few declarations
 * this bridge uses; no development headers are needed to build it. */
typedef struct _GError {
    uint32_t domain;
    int32_t code;
    char *message;
} GError;

typedef int gboolean;
#ifndef TRUE
#define TRUE 1
#endif
#ifndef FALSE
#define FALSE 0
#endif
typedef unsigned long gulong;
typedef void (*GCallback)(void);
typedef struct _GIOChannel GIOChannel;
typedef gboolean (*GIOFunc)(GIOChannel *, int, void *);

typedef struct {
    gulong (*signal_connect_data)(void *, const char *, GCallback, void *, void *, int);
    void *(*object_ref)(void *);
    GIOChannel *(*io_channel_unix_new)(int);
    unsigned int (*io_add_watch)(GIOChannel *, int, GIOFunc, void *);
    double (*download_progress)(void *);
    uint64_t (*download_received)(void *);
    void *(*download_response)(void *);
    uint64_t (*response_length)(void *);
    void (*download_set_destination)(void *, const char *);
    void (*download_set_allow_overwrite)(void *, gboolean);
    void (*download_cancel)(void *);
} Api;

typedef struct Download {
    uint32_t id;
    void *download;
    char name[MAX_NAME];
    char path[MAX_PATH];
    uint64_t total_kib;
    uint64_t got_kib;
    uint32_t percent;
    bool terminal;
    bool cancel_requested;
    int64_t last_progress_us;
    struct Download *next;
} Download;

static Api api;
static bool api_ready;
static bool api_ok;
static void *(*real_get_network_session)(void *);
static void (*real_load_uri)(void *, const char *);
static void *(*real_network_session_default)(void);
static bool real_ready;

static char event_path[MAX_PATH];
static char command_path[MAX_PATH];
static char download_dir[MAX_DIR];
static int event_fd = -1;
static int command_fd = -1;
static bool bridge_started;
static void *covered_session;
static uint32_t next_download_id = 1;
static Download *downloads;
static char command_buffer[1024];
static size_t command_length;

static void logline(const char *fmt, ...) {
    va_list args;
    va_start(args, fmt);
    fputs("[wpe-download] ", stderr);
    vfprintf(stderr, fmt, args);
    fputc('\n', stderr);
    fflush(stderr);
    va_end(args);
}

static void copy_env(char *to, size_t cap, const char *name) {
    const char *value = getenv(name);
    if (value && *value) {
        snprintf(to, cap, "%s", value);
    }
}

__attribute__((constructor)) static void init_environment(void) {
    copy_env(event_path, sizeof event_path, "WPE_EVENT_FIFO");
    copy_env(command_path, sizeof command_path, "WPE_DOWNLOAD_CMD_FIFO");
    copy_env(download_dir, sizeof download_dir, "SKYWARD_DOWNLOAD_DIR");
}

static int64_t monotonic_us(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0;
    return (int64_t)ts.tv_sec * 1000000 + ts.tv_nsec / 1000;
}

static gboolean signal_connect(void *instance, const char *signal, GCallback callback, void *data) {
    if (!api.signal_connect_data) return 0;
    return api.signal_connect_data(instance, signal, callback, data, NULL, 0) != 0;
}

static bool resolve_api(void) {
    if (api_ready) return api_ok;
    api_ready = true;
#define LOAD(field, symbol) (*(void **)(&api.field) = dlsym(RTLD_DEFAULT, symbol))
    LOAD(signal_connect_data, "g_signal_connect_data");
    LOAD(object_ref, "g_object_ref");
    LOAD(io_channel_unix_new, "g_io_channel_unix_new");
    LOAD(io_add_watch, "g_io_add_watch");
    LOAD(download_progress, "webkit_download_get_estimated_progress");
    LOAD(download_received, "webkit_download_get_received_data_length");
    LOAD(download_response, "webkit_download_get_response");
    LOAD(response_length, "webkit_uri_response_get_content_length");
    LOAD(download_set_destination, "webkit_download_set_destination");
    LOAD(download_set_allow_overwrite, "webkit_download_set_allow_overwrite");
    LOAD(download_cancel, "webkit_download_cancel");
#undef LOAD
    api_ok = api.signal_connect_data && api.object_ref && api.io_channel_unix_new && api.io_add_watch &&
        api.download_progress && api.download_received && api.download_response && api.response_length &&
        api.download_set_destination && api.download_set_allow_overwrite && api.download_cancel;
    if (!api_ok) {
        logline("the WebKit or GLib download API is not available");
    }
    return api_ok;
}

static void *next_symbol(const char *name) {
    void *found = dlsym(RTLD_NEXT, name);
    if (found) return found;
    static void *webkit;
    if (!webkit) webkit = dlopen("libWPEWebKit-2.0.so", RTLD_NOW | RTLD_GLOBAL);
    return webkit ? dlsym(webkit, name) : NULL;
}

static bool resolve_real(void) {
    if (real_ready) return real_get_network_session != NULL;
    real_ready = true;
    *(void **)(&real_get_network_session) = next_symbol("webkit_web_view_get_network_session");
    *(void **)(&real_load_uri) = next_symbol("webkit_web_view_load_uri");
    *(void **)(&real_network_session_default) = next_symbol("webkit_network_session_get_default");
    return real_get_network_session != NULL;
}

static void percent_encode(const char *text, char *out, size_t cap) {
    static const char hex[] = "0123456789ABCDEF";
    size_t wrote = 0;
    if (cap == 0) return;
    for (const unsigned char *p = (const unsigned char *)text; *p && wrote + 1 < cap; ++p) {
        unsigned char c = *p;
        bool plain = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
            c == '-' || c == '.' || c == '_' || c == '~';
        if (plain) {
            out[wrote++] = (char)c;
        } else if (wrote + 3 < cap) {
            out[wrote++] = '%';
            out[wrote++] = hex[c >> 4];
            out[wrote++] = hex[c & 0x0f];
        } else {
            break;
        }
    }
    out[wrote] = 0;
}

static int ensure_directory(const char *path) {
    char work[MAX_DIR];
    snprintf(work, sizeof work, "%s", path);
    size_t len = strlen(work);
    while (len > 1 && work[len - 1] == '/') work[--len] = 0;
    if (!work[0]) return -1;
    for (char *p = work + 1; *p; ++p) {
        if (*p != '/') continue;
        *p = 0;
        if (mkdir(work, 0755) != 0 && errno != EEXIST) {
            return -1;
        }
        *p = '/';
    }
    if (mkdir(work, 0755) != 0 && errno != EEXIST) return -1;
    return 0;
}

static size_t utf8_length(unsigned char first) {
    if (first < 0x80) return 1;
    if ((first & 0xe0) == 0xc0) return 2;
    if ((first & 0xf0) == 0xe0) return 3;
    if ((first & 0xf8) == 0xf0) return 4;
    return 0;
}

static bool utf8_continuation(unsigned char byte) {
    return (byte & 0xc0) == 0x80;
}

/* Keep a suggested filename to one clean component.  UTF-8 names are kept;
 * path separators and control characters become underscores, leading dots
 * and spaces go, and the result fits with room for a collision suffix. */
static void sanitize_name(const char *suggested, char *out, size_t cap) {
    const char *source = (suggested && *suggested) ? suggested : "download";
    size_t wrote = 0;
    bool started = false;
    for (size_t at = 0; source[at] && wrote + 1 < cap;) {
        unsigned char c = (unsigned char)source[at];
        if (c < 0x80) {
            if (c == '/' || c == '\\' || c < 0x20 || c == 0x7f) {
                out[wrote++] = '_';
                started = true;
                ++at;
                continue;
            }
            if (!started && (c == '.' || c == ' ')) {
                ++at;
                continue;
            }
            out[wrote++] = (char)c;
            started = true;
            ++at;
            continue;
        }
        size_t need = utf8_length(c);
        bool valid = need > 0;
        for (size_t i = 1; valid && i < need; ++i) {
            valid = source[at + i] && utf8_continuation((unsigned char)source[at + i]);
        }
        if (!valid) {
            ++at;
            continue;
        }
        if (wrote + need + 1 >= cap) break;
        memcpy(out + wrote, source + at, need);
        wrote += need;
        started = true;
        at += need;
    }
    while (wrote > 0 && (out[wrote - 1] == ' ' || out[wrote - 1] == '.')) --wrote;
    if (wrote == 0) {
        const char fallback[] = "download";
        if (cap > 1) {
            size_t copy = sizeof fallback - 1;
            if (copy >= cap) copy = cap - 1;
            memcpy(out, fallback, copy);
            wrote = copy;
        }
    }
    out[wrote] = 0;
}

static bool path_exists(const char *path) {
    return access(path, F_OK) == 0;
}

static void unique_name(const char *dir, const char *base, char *name, size_t name_cap, char *path, size_t path_cap) {
    snprintf(name, name_cap, "%s", base);
    snprintf(path, path_cap, "%s/%s", dir, name);
    if (!path_exists(path)) return;
    const char *dot = strrchr(base, '.');
    int stem = dot ? (int)(dot - base) : (int)strlen(base);
    const char *extension = dot ? dot : "";
    for (unsigned suffix = 2; suffix < 1000; ++suffix) {
        char candidate[MAX_NAME];
        snprintf(candidate, sizeof candidate, "%.*s (%u)%s", stem, base, suffix, extension);
        snprintf(path, path_cap, "%s/%s", dir, candidate);
        if (!path_exists(path)) {
            snprintf(name, name_cap, "%s", candidate);
            return;
        }
    }
    time_t now = time(NULL);
    snprintf(name, name_cap, "download-%lld", (long long)now);
    snprintf(path, path_cap, "%s/%s", dir, name);
}

static void update_counts(Download *record) {
    if (!record || !record->download || !api.download_progress) return;
    double progress = api.download_progress(record->download);
    if (progress < 0.0) progress = 0.0;
    if (progress > 1.0) progress = 1.0;
    record->percent = (uint32_t)(progress * 100.0 + 0.5);
    record->got_kib = api.download_received(record->download) / 1024;
    void *response = api.download_response(record->download);
    uint64_t total = response ? api.response_length(response) : 0;
    record->total_kib = total / 1024;
}

static int ensure_event_fd(void) {
    if (event_fd >= 0) return event_fd;
    if (!event_path[0]) return -1;
    event_fd = open(event_path, O_WRONLY | O_NONBLOCK | O_CLOEXEC);
    return event_fd;
}

static void emit_download(Download *record, const char *state, const char *error) {
    if (!record) return;
    char name[3 * MAX_NAME + 1];
    char path[3 * MAX_PATH + 1];
    char reason[3 * MAX_ERROR + 1];
    percent_encode(record->name, name, sizeof name);
    percent_encode(record->path, path, sizeof path);
    percent_encode(error ? error : "", reason, sizeof reason);
    char line[EVENT_LINE];
    int length = snprintf(line, sizeof line,
        "DOWNLOAD\t%" PRIu32 "\t%s\t%" PRIu32 "\t%" PRIu64 "\t%" PRIu64 "\t%s\t%s\t%s\n",
        record->id, state, record->percent, record->total_kib, record->got_kib, name, path, reason);
    if (length <= 0 || (size_t)length >= sizeof line) return;
    int descriptor = ensure_event_fd();
    if (descriptor < 0) return;
    ssize_t written = write(descriptor, line, (size_t)length);
    if (written != length) {
        if (written < 0 && errno == EPIPE) {
            close(event_fd);
            event_fd = -1;
        }
    }
}


static gboolean on_destination(void *download, const char *suggested, void *data) {
    Download *record = data;
    if (!record || record->terminal) return TRUE;
    if (!download_dir[0] || ensure_directory(download_dir) != 0) {
        record->terminal = true;
        emit_download(record, "failed", "could not create the download directory");
        return FALSE;
    }
    char base[MAX_BASE + 1];
    sanitize_name(suggested, base, sizeof base);
    unique_name(download_dir, base, record->name, sizeof record->name, record->path, sizeof record->path);
    api.download_set_allow_overwrite(download, 0);
    api.download_set_destination(download, record->path);
    update_counts(record);
    emit_download(record, "started", NULL);
    logline("download %" PRIu32 " -> %s", record->id, record->path);
    return TRUE;
}

static void on_received(void *download, uint64_t length, void *data) {
    (void)download;
    (void)length;
    Download *record = data;
    if (!record || record->terminal || !record->path[0]) return;
    int64_t now = monotonic_us();
    if (record->last_progress_us && now - record->last_progress_us < 100000) return;
    record->last_progress_us = now;
    update_counts(record);
    emit_download(record, "progress", NULL);
}

static void on_failed(void *download, GError *error, void *data) {
    (void)download;
    Download *record = data;
    if (!record || record->terminal) return;
    record->terminal = true;
    const char *message = (error && error->message && *error->message) ? error->message : "download failed";
    emit_download(record, record->cancel_requested ? "cancelled" : "failed", record->cancel_requested ? NULL : message);
    logline("download %" PRIu32 " %s: %s", record->id, record->cancel_requested ? "cancelled" : "failed", record->cancel_requested ? "" : message);
}

static void on_finished(void *download, void *data) {
    (void)download;
    Download *record = data;
    if (!record || record->terminal) return;
    record->terminal = true;
    update_counts(record);
    record->percent = 100;
    if (record->total_kib) record->got_kib = record->total_kib;
    emit_download(record, "finished", NULL);
    logline("download %" PRIu32 " finished", record->id);
}

static void on_download_started(void *session, void *download, void *data) {
    (void)session;
    (void)data;
    if (!api_ok || !download) return;
    Download *record = calloc(1, sizeof *record);
    if (!record) return;
    record->id = next_download_id++;
    record->download = api.object_ref(download);
    snprintf(record->name, sizeof record->name, "download");
    record->next = downloads;
    downloads = record;
    if (!download_dir[0]) {
        snprintf(download_dir, sizeof download_dir, "/tmp/skyward-browser");
    }
    signal_connect(download, "decide-destination", (GCallback)on_destination, record);
    signal_connect(download, "received-data", (GCallback)on_received, record);
    signal_connect(download, "failed", (GCallback)on_failed, record);
    signal_connect(download, "finished", (GCallback)on_finished, record);
}

static void cancel_download(uint32_t id) {
    for (Download *record = downloads; record; record = record->next) {
        if (record->id == id && !record->terminal) {
            record->cancel_requested = true;
            if (record->download && api.download_cancel) api.download_cancel(record->download);
            logline("download %" PRIu32 " cancel requested", id);
            return;
        }
    }
}

static void handle_command(const char *line) {
    if (strncmp(line, "DOWNLOAD_CANCEL\t", 16) == 0) {
        char *end = NULL;
        unsigned long id = strtoul(line + 16, &end, 10);
        if (end != line + 16) cancel_download((uint32_t)id);
    }
}

static gboolean on_command_ready(GIOChannel *channel, int condition, void *data) {
    (void)channel;
    (void)data;
    gboolean keep = (condition & (8 | 16 | 32)) == 0;
    char buffer[256];
    for (;;) {
        ssize_t got = read(command_fd, buffer, sizeof buffer);
        if (got > 0) {
            if (command_length + (size_t)got >= sizeof command_buffer) command_length = 0;
            memcpy(command_buffer + command_length, buffer, (size_t)got);
            command_length += (size_t)got;
            for (;;) {
                char *newline = memchr(command_buffer, '\n', command_length);
                if (!newline) break;
                size_t line_length = (size_t)(newline - command_buffer);
                if (line_length >= MAX_COMMAND) line_length = MAX_COMMAND - 1;
                char line[MAX_COMMAND];
                memcpy(line, command_buffer, line_length);
                line[line_length] = 0;
                if (line_length > 0 && line[line_length - 1] == '\r') line[line_length - 1] = 0;
                handle_command(line);
                size_t consumed = (size_t)(newline - command_buffer) + 1;
                memmove(command_buffer, command_buffer + consumed, command_length - consumed);
                command_length -= consumed;
            }
            continue;
        }
        if (got < 0 && errno == EINTR) continue;
        if (got < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) break;
        break;
    }
    return keep;
}

static void start_bridge(void) {
    if (bridge_started) return;
    bridge_started = true;
    signal(SIGPIPE, SIG_IGN);
    if (!resolve_api()) {
        logline("download bridge disabled: no WebKit download API");
        return;
    }
    if (download_dir[0]) {
        if (ensure_directory(download_dir) != 0) {
            logline("download directory %s is not writable", download_dir);
        }
    } else {
        snprintf(download_dir, sizeof download_dir, "/tmp/skyward-browser");
        ensure_directory(download_dir);
    }
    ensure_event_fd();
    if (command_path[0]) {
        command_fd = open(command_path, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
        if (command_fd >= 0) {
            GIOChannel *channel = api.io_channel_unix_new(command_fd);
            if (channel) {
                api.io_add_watch(channel, 1 | 8 | 16 | 32, on_command_ready, NULL);
            } else {
                close(command_fd);
                command_fd = -1;
            }
        }
    }
}

static void cover_session(void *session) {
    if (!session || session == covered_session) return;
    if (!api_ok) return;
    if (signal_connect(session, "download-started", (GCallback)on_download_started, NULL)) {
        covered_session = session;
        logline("download bridge attached to network session %p", session);
    }
}

__attribute__((visibility("default"))) void *webkit_web_view_get_network_session(void *view) {
    resolve_real();
    start_bridge();
    void *session = real_get_network_session ? real_get_network_session(view) : NULL;
    cover_session(session);
    return session;
}

__attribute__((visibility("default"))) void webkit_web_view_load_uri(void *view, const char *uri) {
    resolve_real();
    start_bridge();
    if (view && real_get_network_session) cover_session(real_get_network_session(view));
    if (real_load_uri) real_load_uri(view, uri);
}

__attribute__((visibility("default"))) void *webkit_network_session_get_default(void) {
    resolve_real();
    start_bridge();
    void *session = real_network_session_default ? real_network_session_default() : NULL;
    cover_session(session);
    return session;
}
