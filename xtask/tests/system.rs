// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the full system. Each test starts the start image in QEMU and reads
//! the log on the serial port.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test stops at the first wrong result"
)]

use core::time::Duration;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Instant;

use xtask::machine::{self, Firmware};
use xtask::{disk, image, repository};

/// Without KVM, the firmware alone can need more than 10 s.
const TIME_LIMIT: Duration = Duration::from_secs(12);

/// One virtual machine that runs. It stops at the end of the test.
struct System {
    qemu: Child,
    lines: Receiver<String>,
    log: Vec<String>,
    folder: PathBuf,
}

impl System {
    fn start(name: &str, firmware: Firmware) -> Self {
        let folder = repository().join("target/system-tests").join(name);
        fs::create_dir_all(&folder).unwrap();
        let image = folder.join("start.img");
        image::build(&image).unwrap();
        let store = folder.join("disk.img");
        disk::prepare(&store).unwrap();
        let mut qemu = machine::command(firmware, &image, &store)
            .unwrap()
            .args(["-display", "none", "-serial", "stdio"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(qemu.stdout.take().unwrap());
        let (sender, lines) = channel();
        thread::spawn(move || {
            for line in output.split(b'\n') {
                let line = String::from_utf8_lossy(&line.unwrap())
                    .trim_end()
                    .to_owned();
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            qemu,
            lines,
            log: Vec::new(),
            folder,
        }
    }

    /// Waits for the next line of the log that contains `text`.
    fn wait_for(&mut self, text: &str) -> String {
        let start = Instant::now();
        loop {
            let rest = TIME_LIMIT.saturating_sub(start.elapsed());
            let Ok(line) = self.lines.recv_timeout(rest) else {
                panic!("no line with {text:?} in the log:\n{}", self.log.join("\n"));
            };
            self.log.push(line.clone());
            if line.contains(text) {
                return line;
            }
        }
    }
}

impl Drop for System {
    fn drop(&mut self) {
        let _ = self.qemu.kill();
        let _ = self.qemu.wait();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn start_image_starts_the_kernel_with_uefi() {
    let mut system = System::start("start-uefi", Firmware::Uefi);
    system.wait_for("Quipu OS 0.1.0");
    system.wait_for("started by Limine 12.12.0 with UEFI");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn start_image_starts_the_kernel_with_bios() {
    let mut system = System::start("start-bios", Firmware::Bios);
    system.wait_for("Quipu OS 0.1.0");
    system.wait_for("started by Limine 12.12.0 with BIOS");
}
