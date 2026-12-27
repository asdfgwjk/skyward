//! AERA Media runtime: protocol, media scanning, runtime preparation and
//! the guarded media worker on Android.

pub mod protocol;
pub mod runtime;
pub mod scan;

#[cfg(target_os = "android")]
pub mod sandbox;
