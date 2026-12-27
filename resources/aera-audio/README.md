# AERA audio stack for the OnePlus Ace 6 (ktm / PLQ110)

This directory carries the pieces of AERA Recovery's ktm device tree that let
Skyward play browser and media PCM through the phone's speaker instead of
only a Bluetooth headset:

- `aera_audio_service.c` is AERA's small AGM/PAL Binder host, changed to load
  the stock libraries from Skyward's `/vendor` mount and to mark readiness
  after both services register. Its NDK build resolves the process-pool and
  service-manager entry points from the recovery's real `libbinder_ndk.so`.
- `bin/aera-pd-mapper`, `bin/aera-dspservice` and
  `bin/aera-audioadsprpcd` are the prebuilt ktm helpers from the same device
  tree. The cellular worker normally supplies the stock `pd-mapper`; the
  helper is only a fallback.
- `aera-audio-bootstrap` is adapted from AERA's ktm bootstrap for Skyward's
  mounts. The stock vendor is already at `/vendor`, the modem firmware at
  `/vendor/firmware_mnt` and `/firmware`, and `/system/lib64` is the Binder
  library servicemanager uses, so the AERA ABI directory lives in `/tmp`.
- `aera-audio.rc` defines the recovery init services the bootstrap starts.

Upstream: <https://github.com/oplus-ktm-dev/android_device_oneplus_ktm-AERA>
at `aera-16.0`, revision `7e75700e2034a5bde3e87b9cea4dbabf837463cd` at the
time of this port. The source files retain AERA's Apache-2.0 headers; the
prebuilt helpers remain the property of their upstream authors.
