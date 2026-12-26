// A minimal MPRIS player that gives BlueZ's AVRCP target a player to
// control.  The headset's play/pause/next/previous buttons are forwarded to
// skyward through a directory of tiny command files.
//
// This runs as a prebuilt glibc binary in the recovery image.  It is built
// against the same libc/libdbus shipped in resources/bluez/root.

#define _GNU_SOURCE
#include <dbus/dbus.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

#define BUS_NAME "org.mpris.MediaPlayer2.skyward"
#define PLAYER_PATH "/org/skyward/MediaPlayer"
#define PLAYER_IFACE "org.mpris.MediaPlayer2.Player"
#define PROPS_IFACE "org.freedesktop.DBus.Properties"
#define ADAPTER_PATH "/org/bluez/hci0"
#define MEDIA1_IFACE "org.bluez.Media1"
#define CMD_DIR "/skyward/run/avrcp-media"
#define LOG_PATH "/skyward/run/avrcp-player.log"

static DBusConnection *conn;
static const char *status = "Playing";
static unsigned long sequence;
static const char *cmd_dir = CMD_DIR;
static const char *log_path = LOG_PATH;

static void logmsg(const char *fmt, ...)
{
    static FILE *file;
    va_list ap;

    if (!file)
        file = fopen(log_path, "a");
    if (!file)
        return;
    va_start(ap, fmt);
    vfprintf(file, fmt, ap);
    va_end(ap);
    fputc('\n', file);
    fflush(file);
}

static void append_string(DBusMessageIter *iter, const char *value)
{
    dbus_message_iter_append_basic(iter, DBUS_TYPE_STRING, &value);
}

static void append_bool(DBusMessageIter *iter, dbus_bool_t value)
{
    dbus_message_iter_append_basic(iter, DBUS_TYPE_BOOLEAN, &value);
}

static void append_variant_string(DBusMessageIter *iter, const char *value)
{
    DBusMessageIter variant;
    dbus_message_iter_open_container(iter, DBUS_TYPE_VARIANT, "s", &variant);
    append_string(&variant, value);
    dbus_message_iter_close_container(iter, &variant);
}

static void append_variant_bool(DBusMessageIter *iter, dbus_bool_t value)
{
    DBusMessageIter variant;
    dbus_message_iter_open_container(iter, DBUS_TYPE_VARIANT, "b", &variant);
    append_bool(&variant, value);
    dbus_message_iter_close_container(iter, &variant);
}

static const char *property_names[] = {
    "PlaybackStatus",
    "Identity",
    "CanPlay",
    "CanPause",
    "CanGoNext",
    "CanGoPrevious",
    "CanControl",
};

static void append_property(DBusMessageIter *iter, const char *name)
{
    if (!strcmp(name, "PlaybackStatus"))
        append_variant_string(iter, status);
    else if (!strcmp(name, "Identity"))
        append_variant_string(iter, "Skyward browser");
    else
        append_variant_bool(iter, TRUE);
}

static void append_dict_entry(DBusMessageIter *dict, const char *name)
{
    DBusMessageIter entry;

    dbus_message_iter_open_container(dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
    append_string(&entry, name);
    append_property(&entry, name);
    dbus_message_iter_close_container(dict, &entry);
}

static void emit_status(void)
{
    DBusMessage *signal;
    DBusMessageIter iter, dict, invalidated;
    const char *iface = PLAYER_IFACE;
    dbus_bool_t empty = FALSE;

    signal = dbus_message_new_signal(PLAYER_PATH, PROPS_IFACE, "PropertiesChanged");
    if (!signal)
        return;
    dbus_message_iter_init_append(signal, &iter);
    append_string(&iter, iface);
    dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "{sv}", &dict);
    append_dict_entry(&dict, "PlaybackStatus");
    dbus_message_iter_close_container(&iter, &dict);
    dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "s", &invalidated);
    dbus_message_iter_close_container(&iter, &invalidated);
    (void)empty;
    dbus_connection_send(conn, signal, NULL);
    dbus_message_unref(signal);
}

static void set_status(const char *value)
{
    if (!strcmp(status, value))
        return;
    status = value;
    emit_status();
}

static void write_command(const char *name)
{
    char path[256], temporary[256];
    int fd;
    ssize_t ignored;

    mkdir(cmd_dir, 0755);
    snprintf(temporary, sizeof(temporary), "%s/.%ld-%09lu", cmd_dir, (long)getpid(), ++sequence);
    snprintf(path, sizeof(path), "%s/%ld-%09lu", cmd_dir, (long)getpid(), sequence);
    fd = open(temporary, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0644);
    if (fd < 0) {
        logmsg("open %s: %s", temporary, strerror(errno));
        return;
    }
    ignored = write(fd, name, strlen(name));
    if (ignored == (ssize_t)strlen(name))
        ignored = write(fd, "\n", 1);
    (void)ignored;
    close(fd);
    if (rename(temporary, path) < 0) {
        logmsg("rename %s: %s", path, strerror(errno));
        unlink(temporary);
        return;
    }
    logmsg("forwarded %s", name);
}

static DBusHandlerResult send_empty_reply(DBusConnection *c, DBusMessage *msg)
{
    DBusMessage *reply = dbus_message_new_method_return(msg);
    if (reply) {
        dbus_connection_send(c, reply, NULL);
        dbus_message_unref(reply);
    }
    return DBUS_HANDLER_RESULT_HANDLED;
}

static DBusHandlerResult handle_properties(DBusConnection *c, DBusMessage *msg)
{
    const char *iface, *name;
    DBusMessage *reply;
    DBusMessageIter iter, dict;
    int i;

    if (dbus_message_is_method_call(msg, PROPS_IFACE, "Get")) {
        if (!dbus_message_get_args(msg, NULL, DBUS_TYPE_STRING, &iface,
                                   DBUS_TYPE_STRING, &name, DBUS_TYPE_INVALID))
            return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
        if (!name || (strcmp(name, "PlaybackStatus") && strcmp(name, "Identity") &&
                      strcmp(name, "CanPlay") && strcmp(name, "CanPause") &&
                      strcmp(name, "CanGoNext") && strcmp(name, "CanGoPrevious") &&
                      strcmp(name, "CanControl"))) {
            DBusMessage *error = dbus_message_new_error(msg, DBUS_ERROR_UNKNOWN_PROPERTY,
                                                         "no such property");
            if (error) {
                dbus_connection_send(c, error, NULL);
                dbus_message_unref(error);
            }
            return DBUS_HANDLER_RESULT_HANDLED;
        }
        reply = dbus_message_new_method_return(msg);
        if (!reply)
            return DBUS_HANDLER_RESULT_HANDLED;
        dbus_message_iter_init_append(reply, &iter);
        append_property(&iter, name);
        dbus_connection_send(c, reply, NULL);
        dbus_message_unref(reply);
        return DBUS_HANDLER_RESULT_HANDLED;
    }

    if (dbus_message_is_method_call(msg, PROPS_IFACE, "GetAll")) {
        if (!dbus_message_get_args(msg, NULL, DBUS_TYPE_STRING, &iface,
                                   DBUS_TYPE_INVALID))
            return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
        reply = dbus_message_new_method_return(msg);
        if (!reply)
            return DBUS_HANDLER_RESULT_HANDLED;
        dbus_message_iter_init_append(reply, &iter);
        dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "{sv}", &dict);
        for (i = 0; i < (int)(sizeof(property_names) / sizeof(property_names[0])); i++)
            append_dict_entry(&dict, property_names[i]);
        dbus_message_iter_close_container(&iter, &dict);
        dbus_connection_send(c, reply, NULL);
        dbus_message_unref(reply);
        return DBUS_HANDLER_RESULT_HANDLED;
    }

    return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
}

static DBusHandlerResult player_message(DBusConnection *c, DBusMessage *msg, void *user_data)
{
    const char *member;
    (void)user_data;

    if (dbus_message_get_type(msg) != DBUS_MESSAGE_TYPE_METHOD_CALL)
        return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;

    if (dbus_message_is_method_call(msg, PLAYER_IFACE, "Play")) {
        write_command("play");
        set_status("Playing");
        return send_empty_reply(c, msg);
    }
    if (dbus_message_is_method_call(msg, PLAYER_IFACE, "Pause")) {
        write_command("pause");
        set_status("Paused");
        return send_empty_reply(c, msg);
    }
    if (dbus_message_is_method_call(msg, PLAYER_IFACE, "Stop")) {
        write_command("stop");
        set_status("Paused");
        return send_empty_reply(c, msg);
    }
    if (dbus_message_is_method_call(msg, PLAYER_IFACE, "Next")) {
        write_command("next");
        return send_empty_reply(c, msg);
    }
    if (dbus_message_is_method_call(msg, PLAYER_IFACE, "Previous")) {
        write_command("previous");
        return send_empty_reply(c, msg);
    }
    if (dbus_message_is_method_call(msg, PLAYER_IFACE, "PlayPause")) {
        write_command("toggle");
        set_status(strcmp(status, "Playing") ? "Playing" : "Paused");
        return send_empty_reply(c, msg);
    }
    if (dbus_message_is_method_call(msg, PROPS_IFACE, "Get") ||
        dbus_message_is_method_call(msg, PROPS_IFACE, "GetAll"))
        return handle_properties(c, msg);
    if (dbus_message_is_method_call(msg, PROPS_IFACE, "Set"))
        return send_empty_reply(c, msg);

    member = dbus_message_get_member(msg);
    (void)member;
    return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
}

static const DBusObjectPathVTable player_vtable = {
    .message_function = player_message,
};

static dbus_bool_t register_player(void)
{
    DBusMessage *msg, *reply;
    DBusMessageIter iter, dict;
    DBusError error;
    dbus_bool_t ok;

    msg = dbus_message_new_method_call("org.bluez", ADAPTER_PATH,
                                       MEDIA1_IFACE, "RegisterPlayer");
    if (!msg)
        return FALSE;
    dbus_message_iter_init_append(msg, &iter);
    {
        const char *path = PLAYER_PATH;
        dbus_message_iter_append_basic(&iter, DBUS_TYPE_OBJECT_PATH, &path);
    }
    dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "{sv}", &dict);
    append_dict_entry(&dict, "PlaybackStatus");
    append_dict_entry(&dict, "Identity");
    append_dict_entry(&dict, "CanPlay");
    append_dict_entry(&dict, "CanPause");
    append_dict_entry(&dict, "CanGoNext");
    append_dict_entry(&dict, "CanGoPrevious");
    append_dict_entry(&dict, "CanControl");
    dbus_message_iter_close_container(&iter, &dict);

    dbus_error_init(&error);
    reply = dbus_connection_send_with_reply_and_block(conn, msg, 3000, &error);
    dbus_message_unref(msg);
    if (!reply) {
        logmsg("RegisterPlayer: %s", error.message ? error.message : "no reply");
        dbus_error_free(&error);
        return FALSE;
    }
    ok = !dbus_message_get_type(reply) || TRUE;
    if (dbus_message_get_type(reply) == DBUS_MESSAGE_TYPE_ERROR) {
        const char *text = dbus_message_get_error_name(reply);
        logmsg("RegisterPlayer error: %s", text ? text : "unknown");
        dbus_message_unref(reply);
        return FALSE;
    }
    dbus_message_unref(reply);
    logmsg("AVRCP player registered");
    return ok;
}

int main(void)
{
    DBusError error;
    int registered = 0;

    if (getenv("SKYWARD_AVRCP_CMD_DIR"))
        cmd_dir = getenv("SKYWARD_AVRCP_CMD_DIR");
    if (getenv("SKYWARD_AVRCP_LOG"))
        log_path = getenv("SKYWARD_AVRCP_LOG");

    dbus_error_init(&error);
    conn = dbus_bus_get(DBUS_BUS_SYSTEM, &error);
    if (!conn) {
        dbus_error_free(&error);
        dbus_error_init(&error);
        conn = dbus_connection_open_private("unix:path=/run/dbus/system_bus_socket", &error);
        if (conn && !dbus_bus_register(conn, &error)) {
            dbus_error_free(&error);
            dbus_connection_close(conn);
            conn = NULL;
        }
    }
    if (!conn) {
        logmsg("cannot connect to the system bus");
        return 1;
    }
    dbus_connection_set_exit_on_disconnect(conn, FALSE);
    dbus_bus_request_name(conn, BUS_NAME, DBUS_NAME_FLAG_DO_NOT_QUEUE, &error);
    dbus_error_free(&error);

    if (!dbus_connection_register_object_path(conn, PLAYER_PATH, &player_vtable, NULL)) {
        logmsg("cannot register %s", PLAYER_PATH);
        return 1;
    }

    while (1) {
        if (!registered)
            registered = register_player();
        if (!dbus_connection_read_write_dispatch(conn, registered ? -1 : 500))
            break;
    }
    logmsg("system bus disconnected");
    return 0;
}
