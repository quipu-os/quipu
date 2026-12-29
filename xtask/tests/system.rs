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
    /// Starts the normal start image.
    fn start(firmware: Firmware) -> Self {
        Self::start_image(firmware, None)
    }

    /// Starts an image with the test kernel, which does this one test.
    fn start_test(test: &str) -> Self {
        Self::start_image(Firmware::Bios, Some(test))
    }

    fn start_image(firmware: Firmware, test: Option<&str>) -> Self {
        // The name of the thread is the name of the test.
        let name = thread::current().name().unwrap().to_owned();
        let folder = repository().join("target/system-tests").join(name);
        fs::create_dir_all(&folder).unwrap();
        let image = folder.join("start.img");
        image::build(&image, test).unwrap();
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

    /// Waits for the next line of the log that contains `text`. A kernel error
    /// before this line fails the test.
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
            assert!(!line.contains("KERNEL ERROR"), "{}", self.log.join("\n"));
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
    let mut system = System::start(Firmware::Uefi);
    system.wait_for("Quipu OS 0.1.0");
    system.wait_for("started by Limine 12.12.0 with UEFI");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn start_image_starts_the_kernel_with_bios() {
    let mut system = System::start(Firmware::Bios);
    system.wait_for("Quipu OS 0.1.0");
    system.wait_for("started by Limine 12.12.0 with BIOS");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
#[should_panic(expected = "KERNEL ERROR")]
fn kernel_error_fails_a_test_that_waits_for_a_different_line() {
    let mut system = System::start_test("panic");
    system.wait_for("this line never comes");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn panic_in_the_kernel_is_a_kernel_error() {
    let mut system = System::start_test("panic");
    let error = system.wait_for("KERNEL ERROR");
    assert!(error.contains("the test asked for a panic"), "{error}");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn instruction_that_does_not_exist_is_a_kernel_error() {
    let mut system = System::start_test("bad-instruction");
    let error = system.wait_for("KERNEL ERROR");
    assert!(error.contains("invalid instruction"), "{error}");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn stack_that_is_too_long_is_a_kernel_error() {
    let mut system = System::start_test("long-stack");
    let error = system.wait_for("KERNEL ERROR");
    assert!(error.contains("double fault"), "{error}");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn no_page_of_the_kernel_permits_write_and_run() {
    System::start_test("map").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn new_page_contains_zeros_and_has_one_user() {
    System::start_test("new-pages").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn write_to_the_code_of_the_kernel_is_a_kernel_error() {
    let mut system = System::start_test("write-code");
    let error = system.wait_for("KERNEL ERROR");
    assert!(error.contains("cannot write to 0xffffffff8"), "{error}");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn write_to_a_constant_of_the_kernel_is_a_kernel_error() {
    let mut system = System::start_test("write-constant");
    let error = system.wait_for("KERNEL ERROR");
    assert!(error.contains("cannot write to 0xffffffff8"), "{error}");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn data_that_runs_as_code_is_a_kernel_error() {
    let mut system = System::start_test("run-data");
    let error = system.wait_for("KERNEL ERROR");
    assert!(error.contains("cannot run code at 0xffffffff8"), "{error}");
}
