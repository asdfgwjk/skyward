# AERA fingerprint helper

`system/bin/aera-fingerprint` is AERA Recovery's authentication-only client
(`aera-core/aeraui/features/security/fingerprint_client.cpp`, Apache-2.0),
copied from the Ace 6 AERA v13 image. `system/lib64/libapexsupport.so`,
`system/bin/hwservicemanager` and `system/bin/logd` are the same AERA v13
system components; `libapexsupport.so` is what the installed ODM's binder
stack needs, `hwservicemanager` lets the HAL's HIDL dependencies work, and
`logd` keeps the phone's system log for the Logs page. The stock vendor
image's `vndservicemanager` is started after `/vendor` mounts. Skyward also
carries the small preparation script and init service that let the installed
ODM's `vendor.oplus.hardware.biometrics.fingerprint@2.1-service_uff` run while
the AERA lock screen is shown. No enrollment, template removal, or lockout
reset is performed.

AERA's Android 16 `logd` needs a `libbase` template instantiation that the
stock recovery `libbase.so` does not export, while the stock `init` needs
symbols that AERA's `libbase.so` dropped.  Therefore `/system/bin/logd` is a
small launcher that runs `/system/bin/logd.bin` with the private
`/system/lib64/aera-logd/libbase.so` first on `LD_LIBRARY_PATH`; the global
libbase, and with it `init`, is left alone.  `logd`'s standard error is
mirrored to `/dev/kmsg` so a start failure is visible in the kernel log.

`libprocessgroup` reads `/etc/task_profiles.json`.  On a booted system `/etc`
is a link to `/system/etc`, but the recovery ramdisk's `/etc` is a real
folder, so the packer adds the same minimal task profiles at
`/etc/task_profiles.json` as it puts in `/system/etc/task_profiles.json`.

AERA's helper is built against Android 16's `libbinder_ndk` and imports
`AIBinder_Class_setTransactionCodeToFunctionNameMap@LIBBINDER_NDK36`; the
recovery's `libbinder_ndk.so` predates that API.  Skyward builds a tiny
versioned no-op shim, `/system/lib64/libskyward-binder-compat.so`, and
preloads it only into the fingerprint helper.  Binder transactions are not
changed.

The recovery's system VINTF manifest declared `IOplusTouch/default` but not
`IFingerprint/default`; the installed ODM's own fragment under `/odm` was not
what the recovery service manager used.  `skyward-fingerprint` therefore
carries `/system/etc/vintf/manifest/manifest_oplus_fingerprint_aidl_v3.xml`
(AIDL v3, matching AERA's `aera.fingerprint.xml`).  This lets the installed
HAL register its own `IFingerprint/default` service.

The fingerprint HAL is prepared as soon as owner data opens and stays up,
as AERA's helper does on a lock screen but without running on the wake path.
That removes the HAL's first initialisation from double-tap wake and
fingerprint illumination.  The helper itself still runs only on the lock
screen or AOD.  `skyward-fingerprint.rc` no longer stops the HAL when the
helper stops; it stops it if owner data closes again.  A successful
preparation leaves `vendor.skyward.fingerprint.prepared=1`, so a later lock
screen retry is a quick no-op.

The touch panel's own `KEY_WAKEUP` event is also read from the touch device
itself (not only from separate button devices), so the controller's double
tap can wake the panel without waiting for two reported touch coordinates.

The ultrasonic fingerprint HAL routes touches through the installed ODM's
`IOplusTouch` AIDL service.  The ODM init already starts its own
`/odm/bin/hw/vendor-oplus-hardware-touch-V2-hbp5-service`, which registers
`IOplusTouch/default`.  r313 and r314 also set `vendor.firmware.tp.copy=1`
and carried a second HBP5 under `/system/bin/hw`; the logs showed the stock
recovery's action then starting a second, socket-less HBP5 and another
touchDaemon.  Skyward no longer sets that property or carries the duplicate;
one ODM touch service remains.  The prepare script still creates the
`/data/vendor/touch*` folders and fixes the touch device nodes the ODM's
`on boot` rules normally handle.
