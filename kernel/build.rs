// SPDX-License-Identifier: GPL-3.0-or-later

//! Gives the linker the memory layout of the kernel.

use core::error::Error;
use std::env;
use std::fs;
use std::path::Path;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=kernel.ld");
    // On Linux, the package builds a small program without a kernel in it.
    if env::var("CARGO_CFG_TARGET_OS")? == "none" {
        // Cargo corrects the path of its output folder when the repository
        // moves, but not the path of a source file.
        let layout = Path::new(&env::var("OUT_DIR")?).join("kernel.ld");
        fs::copy("kernel.ld", &layout)?;
        println!(
            "cargo:rustc-link-arg-bins=--script={}",
            layout.to_str().ok_or("the path is not UTF-8")?
        );
        println!("cargo:rustc-link-arg-bins=--no-pie");
    }
    Ok(())
}
