//! Print the anti-rollback a package or an xbl_config image carries:
//! `cargo run --example arb -- <package.zip | xbl_config.img>`

use std::path::Path;

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("a package or an image");
    let path = Path::new(&path);
    let arb = if path.extension().is_some_and(|e| e == "zip") {
        skyward_install::arb::of_package(path)?
    } else {
        skyward_install::arb::of_image(&std::fs::read(path)?)?
    };
    println!("{arb:?}");
    Ok(())
}
