//! AERA Media runtime: protocol, media scanning, runtime preparation and
//! the guarded media worker on Android.

pub mod protocol;
pub mod runtime;
pub mod scan;

#[cfg(any(target_os = "android", target_os = "linux"))]
pub mod seccomp;

#[cfg(target_os = "android")]
pub mod sandbox;
