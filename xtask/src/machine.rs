// SPDX-License-Identifier: GPL-3.0-or-later

//! The virtual machine in which Quipu runs.

use std::env;
use std::path::Path;
use std::process::Command;

use crate::{Result, output};

const QEMU: &str = "qemu-system-x86_64";

/// The program that starts the bootloader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Firmware {
    /// UEFI, as on a real PC of today.
    Uefi,
    /// BIOS, as on an old PC.
    Bios,
}

/// The files of UEFI: the place on Arch, on Debian and Ubuntu, and on Fedora.
const UEFI_FILES: [&str; 3] = [
    "/usr/share/edk2/x64/OVMF_CODE.4m.fd",
    "/usr/share/OVMF/OVMF_CODE_4M.fd",
    "/usr/share/edk2/ovmf/OVMF_CODE.fd",
];

/// Returns the command that starts QEMU with the virtual machine of the
/// specification. The caller adds the window and the serial port.
///
/// # Errors
///
/// Returns an error when this computer has no UEFI firmware for QEMU.
pub fn command(firmware: Firmware, image: &Path, disk: &Path) -> Result<Command> {
    // `setpriv` tells Linux to stop QEMU when the thread that started it ends.
    // Otherwise a QEMU without a window can stay, and it locks the disk.
    let mut qemu = Command::new("setpriv");
    qemu.args(["--pdeathsig", "TERM", QEMU]);
    qemu.args(["-machine", "q35", "-smp", "1", "-m", "256M"]);
    // KVM is much faster. Without it, QEMU calculates each instruction.
    qemu.args(["-accel", "kvm", "-accel", "tcg", "-cpu", "max"]);
    qemu.args(["-nodefaults", "-no-reboot", "-vga", "std"]);
    if firmware == Firmware::Uefi {
        let file = UEFI_FILES
            .iter()
            .find(|file| Path::new(file).exists())
            .ok_or("no UEFI firmware for QEMU: install the package edk2-ovmf or ovmf")?;
        qemu.args([
            "-drive",
            &format!("if=pflash,format=raw,readonly=on,file={file}"),
        ]);
    }
    // The start image is not a virtio disk, so that the only virtio disk is
    // the one with the store. Its controller comes before the store, because
    // UEFI writes its settings to the first file system that it finds. With
    // `snapshot`, this does not change the image.
    qemu.args(["-drive", &drive("start", image, "snapshot=on")?]);
    qemu.args(["-device", "ich9-ahci,id=start-disk"]);
    qemu.args(["-device", "ide-hd,bus=start-disk.0,drive=start,bootindex=0"]);
    // With `writeback`, a flush of Quipu goes to the disk of the computer. The
    // mode `unsafe` ignores it, and a power failure would then lose a save.
    qemu.args(["-drive", &drive("store", disk, "cache=writeback")?]);
    qemu.args(["-device", "virtio-blk-pci,drive=store"]);
    qemu.args(["-device", "virtio-keyboard-pci"]);
    Ok(qemu)
}

/// Returns the type of window that QEMU can open here, or "none".
///
/// # Errors
///
/// Returns an error when this computer has no QEMU.
pub fn display() -> Result<&'static str> {
    let types = output(Command::new(QEMU).args(["-display", "help"]))?;
    let desktop = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| env::var_os(name).is_some_and(|value| !value.is_empty()));
    let window = ["gtk", "sdl"]
        .into_iter()
        .find(|window| types.lines().any(|line| line == *window));
    Ok(window.filter(|_| desktop).unwrap_or("none"))
}

fn drive(name: &str, file: &Path, options: &str) -> Result<String> {
    let file = file.to_str().ok_or("the path of a disk is not UTF-8")?;
    // QEMU uses two commas for a comma in a path.
    let file = file.replace(',', ",,");
    Ok(format!(
        "if=none,id={name},format=raw,{options},file={file}"
    ))
}
