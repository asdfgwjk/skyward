# AERA fingerprint helper

`system/bin/aera-fingerprint` is AERA Recovery's authentication-only client
(`aera-core/aeraui/features/security/fingerprint_client.cpp`, Apache-2.0),
copied from the Ace 6 AERA v13 image. `system/lib64/libapexsupport.so` is
the same AERA v13 library the installed ODM's binder stack needs. Skyward
also carries the small
preparation script and init service that let the installed ODM's
`vendor.oplus.hardware.biometrics.fingerprint@2.1-service_uff` run while the
AERA lock screen is shown. No enrollment, template removal, or lockout reset
is performed.
