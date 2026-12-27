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
in this directory. Skyward's Rust worker applies AERA's seccomp policy and
RLIMITs (512 descriptors, 192 tasks, no cores, 64 MiB files), joins a 1 GiB
memory cgroup that Skyward mounts at `/dev/memcg` when the recovery init has
not, and runs its own process group for cleanup. The seccomp program is a
port of `aeraui/features/browser/jail_policy.hpp`, and the limit values and
mount layout follow `aeraui/features/browser/jail_main.cpp` from
[AERA Recovery](https://github.com/AERA-Recovery/android_bootable_recovery).

Skyward also adds a JPEG decoder from Alpine Linux (built against the same
GStreamer 1.26.9) so Motion JPEG recordings play; see `NOTICE.md` and the
accompanying license files.
