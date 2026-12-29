// SPDX-License-Identifier: GPL-3.0-or-later

//! Gives the linker the memory layout of the kernel.

use std::env;

fn main() {
    println!("cargo:rerun-if-changed=kernel.ld");
    // On Linux, the package builds a small program without a kernel in it.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let folder = env!("CARGO_MANIFEST_DIR");
        println!("cargo:rustc-link-arg-bins=--script={folder}/kernel.ld");
        println!("cargo:rustc-link-arg-bins=--no-pie");
    }
}
