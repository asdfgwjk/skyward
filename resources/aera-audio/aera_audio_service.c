/*
 * Copyright (C) 2026 AERA Recovery Project contributors
 * SPDX-License-Identifier: Apache-2.0
 *
 * Small recovery-side host for Qualcomm's device-matched AGM implementation.
 * The proprietary implementation remains on the installed stock vendor at
 * /vendor/lib64, which Skyward mounts, and is loaded only on Ktm. Plugins
 * never receive /dev/snd or partition access.
 *
 * Adapted from AERA Recovery's Ktm device tree for Skyward, whose stock
 * vendor is mounted at /vendor rather than under /mnt/aera-stock.
 */
#include <android/binder_ibinder.h>
#include <android/log.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <unistd.h>

#include <stdio.h>
#include <string.h>

static const char kTag[] = "AERAAudio";
static const char kAgmService[] =
    "/vendor/lib64/libagmipcservice.so";
static const char kPalService[] =
    "/vendor/lib64/libpalipcservice.so";
static const char kReadyFile[] = "/tmp/aera-audio-agm-ready";

// The NDK's libbinder_ndk stub does not export the process-pool functions
// or AServiceManager_checkService, which AOSP's platform build does. The
// recovery's real libbinder_ndk has them, so take their addresses from the
// loaded library at run time.
static void (*g_set_threads)(uint32_t);
static void (*g_start_threads)(void);
static void (*g_join_threads)(void);
static AIBinder* (*g_check_service)(const char*);

static void Log(int priority, const char* message) {
  __android_log_write(priority, kTag, message);
  fprintf(stderr, "%s\n", message);
}

static void* RegisterServiceLibrary(const char* path, const char* descriptor,
                                    const char* label) {
  void* library = dlopen(path, RTLD_NOW | RTLD_LOCAL);
  if (!library) {
    const char* error = dlerror();
    __android_log_print(ANDROID_LOG_ERROR, kTag, "%s load failed: %s", label,
                        error ? error : "unknown dynamic-linker error");
    return NULL;
  }

  dlerror();
  void (*register_service)(void) = dlsym(library, "registerService");
  const char* symbol_error = dlerror();
  if (!register_service || symbol_error) {
    __android_log_print(ANDROID_LOG_ERROR, kTag, "%s symbol failed: %s", label,
                        symbol_error ? symbol_error : "registerService missing");
    dlclose(library);
    return NULL;
  }

  register_service();
  AIBinder* service = g_check_service(descriptor);
  if (!service) {
    __android_log_print(ANDROID_LOG_ERROR, kTag,
                        "%s registration was rejected for %s", label,
                        descriptor);
    dlclose(library);
    return NULL;
  }
  AIBinder_decStrong(service);
  __android_log_print(ANDROID_LOG_INFO, kTag, "%s registered.", label);
  return library;
}

int main(int argc, char** argv) {
  if (argc != 2 || strcmp(argv[1], "--ktm-stock-agm") != 0) {
    Log(ANDROID_LOG_ERROR, "Refusing to start without the Ktm stock AGM mode.");
    return 64;
  }
  if (getuid() != 0 || access(kAgmService, R_OK) != 0 ||
      access(kPalService, R_OK) != 0) {
    Log(ANDROID_LOG_ERROR, "The read-only stock audio runtime is unavailable.");
    return 66;
  }

  void* binder = dlopen("libbinder_ndk.so", RTLD_NOW | RTLD_GLOBAL);
  if (!binder) {
    const char* error = dlerror();
    Log(ANDROID_LOG_ERROR, error ? error : "libbinder_ndk.so did not open");
    return 67;
  }
  g_set_threads = (void (*)(uint32_t))dlsym(binder,
      "ABinderProcess_setThreadPoolMaxThreadCount");
  g_start_threads = (void (*)(void))dlsym(binder,
      "ABinderProcess_startThreadPool");
  g_join_threads = (void (*)(void))dlsym(binder,
      "ABinderProcess_joinThreadPool");
  g_check_service = (AIBinder* (*)(const char*))dlsym(binder,
      "AServiceManager_checkService");
  if (!g_set_threads || !g_start_threads || !g_join_threads || !g_check_service) {
    Log(ANDROID_LOG_ERROR, "The recovery libbinder_ndk has no AGM entry points.");
    return 67;
  }
  g_set_threads(8);
  g_start_threads();

  void* agm_library = RegisterServiceLibrary(
      kAgmService, "vendor.qti.hardware.agm.IAGM/default", "Ktm stock AGM");
  if (!agm_library) {
    return 70;
  }
  void* pal_library = RegisterServiceLibrary(
      kPalService, "vendor.qti.hardware.pal.IPAL/default", "Ktm stock PAL");
  if (!pal_library) {
    dlclose(agm_library);
    return 70;
  }

  Log(ANDROID_LOG_INFO, "Ktm stock AGM/PAL audio services are ready.");
  const int ready = open(kReadyFile, O_WRONLY | O_CREAT | O_TRUNC, 0644);
  if (ready >= 0) {
    const char mark[] = "1\n";
    if (write(ready, mark, sizeof(mark) - 1) < 0) {
      __android_log_print(ANDROID_LOG_ERROR, kTag, "could not write %s", kReadyFile);
    }
    close(ready);
  }
  g_join_threads();
  Log(ANDROID_LOG_ERROR, "Audio Binder thread pool exited unexpectedly.");
  dlclose(pal_library);
  dlclose(agm_library);
  return 70;
}
