# AERA Media runtime

Skyward's Media page is a port of the host side of AERA's official
[AERA Media](https://github.com/AERA-Plugins/media) plugin, at `v1.2.2`
(commit `9310095d97c05c49b31c1ca72d069d15888b5d35`).

The media worker itself is not stored in the recovery image. On the first
open of the Media page, Skyward checks the upstream `plugin.json`, verifies
and unpacks the runtime payload, and keeps it under
`/sdcard/Download/Skyward/media` and `/skyward/run`. The pinned fallback is:

- `runtime.xz`: 7,090,632 bytes, SHA-256
  `69dadbe457ce91406639b79bc9991dd98e111452e54ce351a8458f9f7f084818`
- expanded: 26,409,652 bytes, 64 members, SHA-256
  `6ffaefb16a62e3d891eeb914b9436f2e1d85c087439a557c02aad121d52e70e3`

Skyward runs the worker as UID 99092 with supplementary group `media_rw`,
in a private mount namespace with read-only storage and a read-only runtime,
but its `/tmp`, `/dev/shm` and `/proc` are private mounts. Video frames come
back through the worker's sealed shared-memory channel, and PCM goes to the
same root-owned AERA audio bridge the browser uses. The library scan, lazy
preview scheduling, timeline, and chrome behaviour follow AERA's
`aeraui/scenes/media_scene.cpp`.

AERA Media is licensed under the Apache License 2.0; the full license text is
in this directory.
