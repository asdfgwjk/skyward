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

The ultrasonic fingerprint HAL routes touches through the installed ODM's
`IOplusTouch` AIDL service.  The recovery does not run the ODM's init, so
`skyward-fingerprint.rc` starts the ODM's own `touchDaemon` and
`vendor-oplus-hardware-touch-V2-hbp5-service` (registered as
`vendor.oplus.hardware.touch.IOplusTouch/default`) before the fingerprint
HAL.  `touchDaemon` is kept across lock/unlock; the AIDL service is stopped
with the HAL.  The prepare script creates the `/data/vendor/touch*` folders
and fixes the touch device nodes the ODM's `on boot` rules normally handle.
