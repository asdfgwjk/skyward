//! KernelSU GKI LKM boot-image inspection and patching.

pub mod patch;

pub use patch::{inspect_image, patch_lkm, sha1_hex, unpatch_lkm, BootState, BACKUP_FILENAME};
