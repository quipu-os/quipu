// SPDX-License-Identifier: GPL-3.0-or-later

//! Tells the linker that a program has fixed addresses.

use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "none") {
        println!("cargo:rustc-link-arg-bins=--no-pie");
    }
}
