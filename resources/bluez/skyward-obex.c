// Read the phone's PBAP phonebook and MAP message folders through BlueZ's
// OBEX client.  Output is tab-separated text for skyward's Bluetooth pages:
//
//   contacts <address>  ->  contact-name <TAB> vcard-handle
//   messages <address>  ->  folder <TAB> object <TAB> subject <TAB> sender <TAB> timestamp

#define _GNU_SOURCE
#include <dbus/dbus.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define OBEX_SERVICE "org.bluez.obex"
#define OBEX_CLIENT_PATH "/org/bluez/obex"
#define CLIENT_IFACE "org.bluez.obex.Client1"
#define PBAP_IFACE "org.bluez.obex.PhonebookAccess1"
#define MAP_IFACE "org.bluez.obex.MessageAccess1"

static DBusConnection *conn;

static void clean_copy(const char *text, char *out, size_t size)
{
    size_t i = 0;
    if (!text)
        text = "";
    for (; *text && i + 1 < size; text++) {
        char ch = *text;
        if (ch == '\t' || ch == '\n' || ch == '\r')
            ch = ' ';
        out[i++] = ch;
    }
    out[i] = 0;
}

static void report_error(const char *what, DBusError *error)
{
    if (dbus_error_is_set(error))
        fprintf(stderr, "%s: %s\n", what, error->message);
    else
        fprintf(stderr, "%s failed\n", what);
    dbus_error_free(error);
    dbus_error_init(error);
}

static DBusMessage *call_with_empty_dict(const char *path, const char *iface,
                                         const char *method, DBusError *error)
{
    DBusMessage *message = dbus_message_new_method_call(OBEX_SERVICE, path, iface, method);
    DBusMessageIter iter, dict;
    DBusMessage *reply;

    if (!message)
        return NULL;
    dbus_message_iter_init_append(message, &iter);
    dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "{sv}", &dict);
    dbus_message_iter_close_container(&iter, &dict);
    reply = dbus_connection_send_with_reply_and_block(conn, message, 60000, error);
    dbus_message_unref(message);
    return reply;
}

static DBusMessage *call_with_string_dict(const char *path, const char *iface,
                                          const char *method, const char *folder,
                                          DBusError *error)
{
    DBusMessage *message = dbus_message_new_method_call(OBEX_SERVICE, path, iface, method);
    DBusMessageIter iter, dict;
    DBusMessage *reply;

    if (!message)
        return NULL;
    dbus_message_iter_init_append(message, &iter);
    if (folder)
        dbus_message_iter_append_basic(&iter, DBUS_TYPE_STRING, &folder);
    dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "{sv}", &dict);
    dbus_message_iter_close_container(&iter, &dict);
    reply = dbus_connection_send_with_reply_and_block(conn, message, 60000, error);
    dbus_message_unref(message);
    return reply;
}

static DBusMessage *call_with_string(const char *path, const char *iface,
                                     const char *method, const char *value,
                                     DBusError *error)
{
    DBusMessage *message = dbus_message_new_method_call(OBEX_SERVICE, path, iface, method);
    DBusMessage *reply;

    if (!message)
        return NULL;
    dbus_message_append_args(message, DBUS_TYPE_STRING, &value, DBUS_TYPE_INVALID);
    reply = dbus_connection_send_with_reply_and_block(conn, message, 60000, error);
    dbus_message_unref(message);
    return reply;
}

static DBusMessage *call_with_two_strings(const char *path, const char *iface,
                                          const char *method, const char *first,
                                          const char *second, DBusError *error)
{
    DBusMessage *message = dbus_message_new_method_call(OBEX_SERVICE, path, iface, method);
    DBusMessage *reply;

    if (!message)
        return NULL;
    dbus_message_append_args(message, DBUS_TYPE_STRING, &first,
                             DBUS_TYPE_STRING, &second, DBUS_TYPE_INVALID);
    reply = dbus_connection_send_with_reply_and_block(conn, message, 60000, error);
    dbus_message_unref(message);
    return reply;
}

static char *create_session(const char *address, const char *target, DBusError *error)
{
    DBusMessage *message = dbus_message_new_method_call(OBEX_SERVICE, OBEX_CLIENT_PATH,
                                                        CLIENT_IFACE, "CreateSession");
    DBusMessage *reply;
    DBusMessageIter iter, dict;
    const char *key = "Target";
    const char *value = target;
    const char *path = NULL;
    DBusError local;
    char *result = NULL;

    if (!message)
        return NULL;
    dbus_error_init(&local);
    dbus_message_iter_init_append(message, &iter);
    dbus_message_iter_append_basic(&iter, DBUS_TYPE_STRING, &address);
    dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "{sv}", &dict);
    {
        DBusMessageIter entry, variant;
        dbus_message_iter_open_container(&dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
        dbus_message_iter_append_basic(&entry, DBUS_TYPE_STRING, &key);
        dbus_message_iter_open_container(&entry, DBUS_TYPE_VARIANT, "s", &variant);
        dbus_message_iter_append_basic(&variant, DBUS_TYPE_STRING, &value);
        dbus_message_iter_close_container(&entry, &variant);
        dbus_message_iter_close_container(&dict, &entry);
    }
    dbus_message_iter_close_container(&iter, &dict);

    reply = dbus_connection_send_with_reply_and_block(conn, message, 60000, error);
    dbus_message_unref(message);
    if (!reply) {
        dbus_error_free(&local);
        return NULL;
    }
    if (dbus_message_get_type(reply) == DBUS_MESSAGE_TYPE_ERROR ||
        !dbus_message_get_args(reply, &local, DBUS_TYPE_OBJECT_PATH, &path, DBUS_TYPE_INVALID)) {
        if (dbus_error_is_set(&local)) {
            fprintf(stderr, "CreateSession: %s\n", local.message);
            dbus_error_free(&local);
        }
        dbus_message_unref(reply);
        return NULL;
    }
    result = strdup(path);
    dbus_message_unref(reply);
    return result;
}

static void remove_session(const char *path)
{
    DBusMessage *message;
    DBusMessage *reply;
    DBusError error;

    dbus_error_init(&error);
    message = dbus_message_new_method_call(OBEX_SERVICE, OBEX_CLIENT_PATH, CLIENT_IFACE,
                                           "RemoveSession");
    if (!message)
        return;
    dbus_message_append_args(message, DBUS_TYPE_OBJECT_PATH, &path, DBUS_TYPE_INVALID);
    reply = dbus_connection_send_with_reply_and_block(conn, message, 10000, &error);
    if (reply)
        dbus_message_unref(reply);
    if (dbus_error_is_set(&error))
        dbus_error_free(&error);
    dbus_message_unref(message);
}

static void print_pbap_contacts(const char *session)
{
    DBusError error;
    DBusMessage *reply;
    DBusMessageIter iter, array, entry, structure;

    dbus_error_init(&error);
    reply = call_with_two_strings(session, PBAP_IFACE, "Select", "int", "pb", &error);
    if (!reply) {
        report_error("PBAP Select", &error);
        return;
    }
    dbus_message_unref(reply);

    reply = call_with_empty_dict(session, PBAP_IFACE, "List", &error);
    if (!reply) {
        report_error("PBAP List", &error);
        return;
    }
    dbus_message_iter_init(reply, &iter);
    if (dbus_message_iter_get_arg_type(&iter) == DBUS_TYPE_ARRAY) {
        dbus_message_iter_recurse(&iter, &array);
        while (dbus_message_iter_get_arg_type(&array) == DBUS_TYPE_STRUCT) {
            const char *handle = "";
            const char *name = "";
            dbus_message_iter_recurse(&array, &structure);
            if (dbus_message_iter_get_arg_type(&structure) == DBUS_TYPE_STRING)
                dbus_message_iter_get_basic(&structure, &handle);
            if (dbus_message_iter_next(&structure) &&
                dbus_message_iter_get_arg_type(&structure) == DBUS_TYPE_STRING)
                dbus_message_iter_get_basic(&structure, &name);
            {
                char clean_name[512], clean_handle[512];
                clean_copy(name, clean_name, sizeof(clean_name));
                clean_copy(handle, clean_handle, sizeof(clean_handle));
                printf("%s\t%s\n", clean_name, clean_handle);
            }
            dbus_message_iter_next(&array);
        }
    }
    dbus_message_unref(reply);
}

static void extract_map_message(DBusMessageIter *structure, const char *folder)
{
    DBusMessageIter dict, entry, variant;
    const char *object = "";
    const char *subject = "";
    const char *sender = "";
    const char *stamp = "";

    if (dbus_message_iter_get_arg_type(structure) == DBUS_TYPE_OBJECT_PATH)
        dbus_message_iter_get_basic(structure, &object);
    if (!dbus_message_iter_next(structure) ||
        dbus_message_iter_get_arg_type(structure) != DBUS_TYPE_ARRAY)
        return;
    dbus_message_iter_recurse(structure, &dict);
    while (dbus_message_iter_get_arg_type(&dict) == DBUS_TYPE_DICT_ENTRY) {
        const char *key = NULL;
        dbus_message_iter_recurse(&dict, &entry);
        if (dbus_message_iter_get_arg_type(&entry) == DBUS_TYPE_STRING)
            dbus_message_iter_get_basic(&entry, &key);
        if (key && dbus_message_iter_next(&entry) &&
            dbus_message_iter_get_arg_type(&entry) == DBUS_TYPE_VARIANT) {
            dbus_message_iter_recurse(&entry, &variant);
            if (strcmp(key, "Subject") == 0 && dbus_message_iter_get_arg_type(&variant) == DBUS_TYPE_STRING) {
                dbus_message_iter_get_basic(&variant, &subject);
            } else if (strcmp(key, "Sender") == 0 && dbus_message_iter_get_arg_type(&variant) == DBUS_TYPE_STRING) {
                dbus_message_iter_get_basic(&variant, &sender);
            } else if (strcmp(key, "Timestamp") == 0 && dbus_message_iter_get_arg_type(&variant) == DBUS_TYPE_STRING) {
                dbus_message_iter_get_basic(&variant, &stamp);
            }
        }
        dbus_message_iter_next(&dict);
    }
    {
        char clean_object[512], clean_subject[512], clean_sender[512], clean_stamp[256];
        clean_copy(object, clean_object, sizeof(clean_object));
        clean_copy(subject, clean_subject, sizeof(clean_subject));
        clean_copy(sender, clean_sender, sizeof(clean_sender));
        clean_copy(stamp, clean_stamp, sizeof(clean_stamp));
        printf("%s\t%s\t%s\t%s\t%s\n", folder, clean_object, clean_subject, clean_sender, clean_stamp);
    }
}

static void print_map_messages(const char *session, const char *folder)
{
    DBusError error;
    DBusMessage *reply;
    DBusMessageIter iter, array, entry;

    dbus_error_init(&error);
    reply = call_with_string_dict(session, MAP_IFACE, "ListMessages", "", &error);
    if (!reply) {
        dbus_error_free(&error);
        dbus_error_init(&error);
        return;
    }
    dbus_message_iter_init(reply, &iter);
    if (dbus_message_iter_get_arg_type(&iter) == DBUS_TYPE_ARRAY) {
        dbus_message_iter_recurse(&iter, &array);
        while (dbus_message_iter_get_arg_type(&array) == DBUS_TYPE_STRUCT) {
            dbus_message_iter_recurse(&array, &entry);
            extract_map_message(&entry, folder);
            dbus_message_iter_next(&array);
        }
    }
    dbus_message_unref(reply);
}

static char **map_folders(const char *session, int *count)
{
    DBusError error;
    DBusMessage *reply;
    DBusMessageIter iter, array, folder_array, dict, entry, variant;
    char **names = NULL;
    int n = 0;

    *count = 0;
    dbus_error_init(&error);
    reply = call_with_empty_dict(session, MAP_IFACE, "ListFolders", &error);
    if (!reply) {
        dbus_error_free(&error);
        dbus_error_init(&error);
        return NULL;
    }
    dbus_message_iter_init(reply, &iter);
    if (dbus_message_iter_get_arg_type(&iter) != DBUS_TYPE_ARRAY) {
        dbus_message_unref(reply);
        return NULL;
    }
    dbus_message_iter_recurse(&iter, &array);
    while (dbus_message_iter_get_arg_type(&array) == DBUS_TYPE_ARRAY) {
        const char *name = NULL;
        dbus_message_iter_recurse(&array, &folder_array);
        while (dbus_message_iter_get_arg_type(&folder_array) == DBUS_TYPE_DICT_ENTRY) {
            const char *key = NULL;
            dbus_message_iter_recurse(&folder_array, &dict);
            if (dbus_message_iter_get_arg_type(&dict) == DBUS_TYPE_STRING)
                dbus_message_iter_get_basic(&dict, &key);
            if (key && !strcmp(key, "Name") && dbus_message_iter_next(&dict) &&
                dbus_message_iter_get_arg_type(&dict) == DBUS_TYPE_VARIANT) {
                dbus_message_iter_recurse(&dict, &variant);
                if (dbus_message_iter_get_arg_type(&variant) == DBUS_TYPE_STRING)
                    dbus_message_iter_get_basic(&variant, &name);
            }
            dbus_message_iter_next(&folder_array);
        }
        if (name && strcmp(name, ".") && strcmp(name, "..")) {
            char *copy = strdup(name);
            if (copy) {
                {
                    char clean_name[512];
                    clean_copy(copy, clean_name, sizeof(clean_name));
                    free(copy);
                    copy = strdup(clean_name);
                }
                if (!copy)
                    break;
                char **grown = realloc(names, sizeof(char *) * (n + 1));
                if (!grown) {
                    free(copy);
                    break;
                }
                names = grown;
                names[n++] = copy;
            }
        }
        dbus_message_iter_next(&array);
    }
    dbus_message_unref(reply);
    *count = n;
    return names;
}

static int set_folder(const char *session, const char *name)
{
    DBusError error;
    DBusMessage *reply;
    int ok;

    dbus_error_init(&error);
    reply = call_with_string(session, MAP_IFACE, "SetFolder", name, &error);
    if (!reply) {
        dbus_error_free(&error);
        return 0;
    }
    ok = dbus_message_get_type(reply) != DBUS_MESSAGE_TYPE_ERROR;
    dbus_message_unref(reply);
    return ok;
}

static void walk_map(const char *session, const char *folder, int depth)
{
    char **folders;
    int count, i;

    print_map_messages(session, folder);
    if (depth >= 6)
        return;
    folders = map_folders(session, &count);
    if (!folders)
        return;
    for (i = 0; i < count; i++) {
        char child[1024];
        char *slash;
        if (!set_folder(session, folders[i]))
            continue;
        snprintf(child, sizeof(child), "%s%s%s", folder,
                 (folder[0] && folder[strlen(folder) - 1] == '/') ? "" : "/", folders[i]);
        slash = strrchr(child, '/');
        if (slash && slash[1] && strcmp(slash + 1, "..") && strcmp(slash + 1, "."))
            walk_map(session, child, depth + 1);
        set_folder(session, "..");
    }
    for (i = 0; i < count; i++)
        free(folders[i]);
    free(folders);
}

int main(int argc, char **argv)
{
    DBusError error;
    const char *mode;
    const char *address;
    const char *target;
    char *session;

    if (argc < 3) {
        fprintf(stderr, "usage: %s contacts|messages <address>\n", argv[0]);
        return 2;
    }
    mode = argv[1];
    address = argv[2];
    target = !strcmp(mode, "contacts") ? "pbap" : "map";
    if (strcmp(mode, "contacts") && strcmp(mode, "messages")) {
        fprintf(stderr, "unknown mode %s\n", mode);
        return 2;
    }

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
        fprintf(stderr, "cannot connect to the system bus\n");
        return 1;
    }
    dbus_connection_set_exit_on_disconnect(conn, FALSE);

    session = create_session(address, target, &error);
    if (!session) {
        if (dbus_error_is_set(&error))
            report_error("CreateSession", &error);
        else
            fprintf(stderr, "CreateSession failed\n");
        return 1;
    }
    if (!strcmp(mode, "contacts"))
        print_pbap_contacts(session);
    else
        walk_map(session, "/", 0);
    remove_session(session);
    free(session);
    return 0;
}
