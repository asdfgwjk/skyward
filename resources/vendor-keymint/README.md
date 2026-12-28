# Embedded vendor/keymint for the OnePlus Ace 6 (ktm)

The recovery carries a small vendor tree for the KeyMint, GateKeeper, boot
control and QSEECom programs, so a slot whose `super` has no logical
partitions of its own can still open the shared data partition without
taking the other slot's vendor.

`root.tar.xz` holds:

- `vendor/bin/qseecomd`
- `vendor/bin/hw/android.hardware.security.keymint-service-qti`
- `vendor/bin/hw/android.hardware.gatekeeper-service-qti`
- `vendor/bin/hw/android.hardware.boot-service.qti`
- the libraries those programs need that this recovery's own system and
  vendor trees do not carry;
- their init scripts and VINTF descriptions.

Beside the archive, `fstab.qcom` is the source recovery's `recovery.fstab`,
put at `/vendor/etc/fstab.qcom` for a slot whose own vendor is absent.

It is extracted by Skyward to `/skyward/embedded` when the active slot has no
logical partitions and the other slot's system is mounted beside it. The
services are started from that tree and see their libraries in
`/skyward/embedded/lib64` before the recovery's own; the other slot still
supplies the fstab, touchscreen, accounts and phone details.

Source: OrangeFox-R12.0_1-Stable-ktm.img, SHA-256
`3e8c5772deecf05a8f2ee54ac819265f804cacda3f8f277fa950304d4c32bab4`.
These are the vendor's own proprietary files; this copy is for the phone it
was taken from and is not a redistribution of the vendor image.
