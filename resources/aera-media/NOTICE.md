# Codec additions for the AERA Media runtime

The AERA Media v1.2.2 runtime does not carry a JPEG decoder. AERA's own
screen recordings and some phone videos are Motion JPEG in an MP4 container,
so Skyward adds the following files to the verified runtime rootfs after it
is unpacked. They are not part of the upstream AERA payload.

- `usr/lib/gstreamer-1.0/libgstjpeg.so`
  - Alpine Linux `gst-plugins-good` 1.26.9-r0, aarch64
  - SHA-256 `84cd9368b606b629ac7b921c76f9c0de6f0d23985e671874bd274ef31255a046`
  - GStreamer 1.26.9, the same version as the AERA runtime
  - Source: <https://git.alpinelinux.org/aports/tree/community/gst-plugins-good?h=3.23-stable>
  - License: LGPL-2.0-or-later / GPL-2.0-or-later; see `LICENSE.LGPL-2`
    and `LICENSE.GPL-2`.
- `usr/lib/libjpeg.so.8`
  - Alpine Linux `libjpeg-turbo` 3.1.2-r0, aarch64 (`libjpeg.so.8.3.2`)
  - SHA-256 `651f1aadfd88587eec25982640c9a7af64b7e19cafb320f867e07bb1d909f6df`
  - Source: <https://git.alpinelinux.org/aports/tree/main/libjpeg-turbo?h=3.23-stable>
  - License: BSD-3-Clause, IJG and Zlib; see `LICENSE.libjpeg-turbo.md` and
    `README.ijg`.

These additions only allow the `jpegdec` decoder to be found. Other codecs
still depend on what the AERA payload contains.
