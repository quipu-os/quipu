// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the full system. Each test starts the start image in QEMU and reads
//! the log on the serial port.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test stops at the first wrong result"
)]

use core::time::Duration;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use xtask::image::Content;
use xtask::machine::{self, Firmware};
use xtask::{disk, image, repository, run};

/// Without KVM, the firmware alone can need more than 10 s.
const TIME_LIMIT: Duration = Duration::from_secs(120);

/// Returns the folder for the files of this test.
fn folder() -> PathBuf {
    // The name of the thread is the name of the test.
    let name = thread::current().name().unwrap().to_owned();
    let folder = repository().join("target/system-tests").join(name);
    fs::create_dir_all(&folder).unwrap();
    folder
}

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
        Self::start_image(firmware, Content::System, &[])
    }

    /// Starts an image with the test kernel, which does this one test.
    fn start_test(test: &str) -> Self {
        Self::start_image(Firmware::Bios, Content::KernelTest(test), &[])
    }

    /// Starts the normal kernel with programs that do this one test.
    fn start_program_test(test: &str) -> Self {
        Self::start_image(Firmware::Bios, Content::ProgramTest(test), &[])
    }

    fn start_image(firmware: Firmware, content: Content, options: &[&str]) -> Self {
        let disk = folder().join("disk.img");
        Self::start_with_disk(firmware, content, &disk, options)
    }

    /// Starts an image with a different name for the disk, which says more to
    /// QEMU than the path of its file.
    fn start_with_disk(
        firmware: Firmware,
        content: Content,
        disk: &Path,
        options: &[&str],
    ) -> Self {
        let folder = folder();
        let image = folder.join("start.img");
        image::build(&image, content).unwrap();
        disk::prepare(&folder.join("disk.img")).unwrap();
        let mut qemu = machine::command(firmware, &image, disk)
            .unwrap()
            .args(["-display", "none", "-serial", "stdio"])
            .args(options)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(qemu.stdout.take().unwrap());
        let (sender, lines) = channel();
        thread::spawn(move || {
            for line in output.split(b'\n') {
                if sender.send(run::text(&line.unwrap())).is_err() {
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

    /// Stops the machine at once, and starts it again with the same disk.
    fn restart(mut self, content: Content) -> Self {
        self.qemu.kill().unwrap();
        self.qemu.wait().unwrap();
        // The other files of this test stay, too.
        self.folder = PathBuf::new();
        Self::start_image(Firmware::Bios, content, &[])
    }

    /// Waits for the next line of the log that contains `text`. A kernel error
    /// or the panic of a program before this line fails the test.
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
            assert!(
                !line.contains("KERNEL ERROR"),
                "the kernel stopped before {text:?}:\n{}",
                self.log.join("\n")
            );
            assert!(
                !line.contains("PANIC"),
                "a program stopped before {text:?}:\n{}",
                self.log.join("\n")
            );
        }
    }

    /// Reads the log for one more second. An error can come after the last line
    /// that a test expects.
    fn runs_without_error(&mut self) {
        let start = Instant::now();
        while let Some(rest) = Duration::from_secs(1).checked_sub(start.elapsed()) {
            match self.lines.recv_timeout(rest) {
                Ok(line) => self.log.push(line),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    panic!("the machine stopped:\n{}", self.log.join("\n"))
                }
            }
        }
        let log = self.log.join("\n");
        assert!(!log.contains("KERNEL ERROR"), "{log}");
    }
}

impl Drop for System {
    fn drop(&mut self) {
        let _ = self.qemu.kill();
        let _ = self.qemu.wait();
        // After a restart, a different machine uses the folder.
        if !self.folder.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn start_image_starts_the_kernel_with_uefi() {
    let mut system = System::start(Firmware::Uefi);
    system.wait_for("Quipu OS 0.1.0");
    system.wait_for("started by Limine 12.12.0 with UEFI");
    system.wait_for("the kernel is ready");
    system.runs_without_error();
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn memory_of_the_bootloader_is_free_after_the_start() {
    let mut system = System::start(Firmware::Uefi);
    let line = system.wait_for("memory: ");
    let free: u32 = line
        .split_whitespace()
        .find_map(|word| word.parse().ok())
        .unwrap();
    // The machine has 262,144 KiB. With UEFI, Limine uses about 44,000 KiB, and
    // the firmware keeps about 6,000 KiB.
    assert!((240_000..262_144).contains(&free), "{line}");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn start_image_starts_the_kernel_with_bios() {
    let mut system = System::start(Firmware::Bios);
    system.wait_for("Quipu OS 0.1.0");
    system.wait_for("started by Limine 12.12.0 with BIOS");
    system.wait_for("the kernel is ready");
    system.runs_without_error();
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn start_does_not_write_to_the_disk() {
    for firmware in [Firmware::Uefi, Firmware::Bios] {
        let mut system = System::start(firmware);
        system.wait_for("the disk has 262144 blocks");
        system.wait_for("asker stopped");
        // Each write to the empty file would use space on the computer.
        let disk = fs::metadata(system.folder.join("disk.img")).unwrap();
        assert_eq!(disk.blocks(), 0);
    }
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn start_does_not_write_to_a_disk_with_a_file_system() {
    // UEFI can store its settings in the first file system that it finds.
    let store = folder().join("disk.img");
    disk::prepare(&store).unwrap();
    let mformat = Command::new("mformat")
        .args(["-F", "-T", "2097152", "-h", "255", "-s", "63", "-i"])
        .arg(&store)
        .arg("::")
        .status()
        .unwrap();
    assert!(mformat.success());
    let change = |store| fs::metadata(store).unwrap().modified().unwrap();
    let before = change(&store);

    let mut system = System::start(Firmware::Uefi);
    system.wait_for("the kernel is ready");

    assert_eq!(change(&store), before);
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn virtual_machine_has_the_devices_of_the_specification() {
    let folder = folder();
    let image = folder.join("start.img");
    let store = folder.join("disk.img");
    fs::write(&image, [0; 512]).unwrap();
    disk::prepare(&store).unwrap();
    let mut qemu = machine::command(Firmware::Uefi, &image, &store)
        .unwrap()
        // The processor does not start. QEMU only answers the questions.
        .args(["-S", "-display", "none", "-monitor", "stdio"])
        .args(["-serial", "null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut questions = qemu.stdin.take().unwrap();
    questions
        .write_all(b"info qtree\ninfo block\ninfo cpus\ninfo memory_size_summary\nquit\n")
        .unwrap();
    let output = qemu.wait_with_output().unwrap();
    fs::remove_dir_all(&folder).unwrap();
    let answers = String::from_utf8_lossy(&output.stdout);

    for device in [
        "dev: q35-pcihost",
        "dev: virtio-blk-pci",
        "dev: virtio-keyboard-pci",
        "dev: VGA",
        "dev: isa-serial",
        "base memory: 268435456",
    ] {
        assert!(answers.contains(device), "no {device:?} in:\n{answers}");
    }
    assert_eq!(answers.matches("dev: virtio-blk-pci").count(), 1);
    assert_eq!(answers.matches("thread_id=").count(), 1);
    // A mode that ignores a flush has more words in this line.
    let (_, store) = answers.split_once("disk.img (raw)").unwrap();
    let mode = store.lines().find(|line| line.contains("Cache mode"));
    assert_eq!(mode.unwrap().trim(), "Cache mode:       writeback");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn qemu_stops_when_its_task_ends() {
    let folder = folder();
    let image = folder.join("start.img");
    fs::write(&image, [0; 512]).unwrap();
    let store = folder.join("disk.img");
    disk::prepare(&store).unwrap();
    let task = thread::spawn(move || {
        let mut qemu = machine::command(Firmware::Bios, &image, &store)
            .unwrap()
            .args(["-S", "-display", "none", "-monitor", "stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // The monitor writes its first text when QEMU runs.
        let output = qemu.stdout.as_mut().unwrap();
        output.read_exact(&mut [0; 4]).unwrap();
        qemu
    });
    let mut qemu = task.join().unwrap();
    let start = Instant::now();
    while qemu.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(10) {
            qemu.kill().unwrap();
            panic!("QEMU did not stop");
        }
        thread::sleep(Duration::from_millis(10));
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
#[should_panic(expected = "the kernel stopped before")]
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
fn processor_that_cannot_protect_data_is_a_kernel_error() {
    let processor = ["-cpu", "max,-nx"];
    let mut system = System::start_image(Firmware::Bios, Content::System, &processor);
    let error = system.wait_for("KERNEL ERROR");
    assert!(error.contains("the processor has no NX"), "{error}");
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

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn kernel_reads_the_date_of_the_machine_as_utc() {
    let date = ["-rtc", "base=2031-02-03T04:05:06"];
    let mut system = System::start_image(Firmware::Bios, Content::System, &date);
    // The firmware and Limine need some seconds without KVM.
    let line = system.wait_for("clock: 2031-02-03 04:05:");
    assert!(line.ends_with(" UTC"), "{line}");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn time_of_the_kernel_is_as_fast_as_the_time_of_the_computer() {
    let mut system = System::start_test("time");
    system.wait_for("2 seconds start");
    let start = Instant::now();
    system.wait_for("2 seconds end");
    let time = start.elapsed().as_secs_f64();
    assert!((1.9..2.2).contains(&time), "{time} seconds");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn interrupt_does_not_change_a_register() {
    System::start_test("registers").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn second_build_waits_for_the_first_one() {
    let folder = folder();
    let image = folder.join("start.img");
    // The lock of this file is also visible to a different process.
    let lock = File::create(repository().join("target/start-image.lock")).unwrap();
    lock.lock().unwrap();
    let (sender, result) = channel();
    thread::spawn(move || sender.send(image::build(&image, Content::System).is_ok()));

    assert!(result.recv_timeout(Duration::from_secs(3)).is_err());
    lock.unlock().unwrap();
    assert!(result.recv_timeout(TIME_LIMIT).unwrap());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn timer_interrupts_an_endless_loop() {
    System::start_test("timer").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn start_image_without_a_launcher_is_a_kernel_error() {
    let mut system = System::start_test("no-launcher");
    let error = system.wait_for("KERNEL ERROR");
    assert!(error.contains("the start image has no launcher"), "{error}");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn launcher_starts_two_programs_that_send_messages() {
    let mut system = System::start(Firmware::Uefi);
    // The kernel starts only the launcher, and gives it the number 1.
    system.wait_for("program 1: adder started");
    system.wait_for("program 1: asker started");
    system.wait_for("program 3: 20 + 22 = 42");
    system.wait_for("program 1: asker stopped: it finished with the result 0");
    system.runs_without_error();
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn messages_go_to_a_program_and_the_answers_come_back() {
    System::start_program_test("messages").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn notice_does_not_wait() {
    System::start_program_test("notices").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn sender_cannot_find_its_mark() {
    System::start_program_test("mark").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn program_starts_one_time_and_stops_with_a_reason() {
    System::start_program_test("programs").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn program_without_an_access_gets_a_refusal() {
    System::start_program_test("no-access").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn program_that_fails_stops_no_other_program() {
    let mut system = System::start_program_test("faults");
    system.wait_for("program 3 stopped: it read memory that is not permitted: 0x0, at 0x2");
    system.wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn endless_loop_does_not_stop_the_other_programs() {
    System::start_program_test("loop").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn long_kernel_calls_do_not_stop_the_other_programs() {
    System::start_program_test("long-calls").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn change_of_the_program_does_not_change_a_register() {
    System::start_program_test("registers").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn memory_limit_gives_an_error() {
    System::start_program_test("limit").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn two_programs_share_memory() {
    System::start_program_test("shared").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn ten_thousand_starts_do_not_use_up_the_memory() {
    System::start_program_test("starts").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn driver_gets_the_memory_and_the_interrupts_of_a_device() {
    let device = ["-device", "edu"];
    let test = Content::ProgramTest("device");
    System::start_image(Firmware::Bios, test, &device).wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn timer_of_a_program_is_as_fast_as_the_time_of_the_computer() {
    let mut system = System::start_program_test("time");
    let line = system.wait_for("2 seconds start");
    let start = Instant::now();
    // The line ends with the UTC time of the start in nanoseconds.
    let utc: u64 = line.rsplit(' ').next().unwrap().parse().unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    assert!((utc / 1_000_000_000).abs_diff(now.as_secs()) < 10, "{line}");
    system.wait_for("2 seconds end");
    let time = start.elapsed().as_secs_f64();
    assert!((1.9..2.2).contains(&time), "{time} seconds");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn kernel_uses_only_the_protection_that_the_processor_has() {
    // Such a processor has no numbers for the memory maps in its cache.
    let processor = ["-cpu", "max,-pcid,-smap,-smep,-umip,-spec-ctrl,-ibpb"];
    let test = Content::ProgramTest("messages");
    let mut system = System::start_image(Firmware::Bios, test, &processor);
    system.wait_for("protection: none");
    system.wait_for("TEST PASSED");
}

/// Returns true when QEMU uses KVM, and the processor of this computer has a
/// function with this name.
fn processor_has(name: &str) -> bool {
    let kvm = File::options().read(true).write(true).open("/dev/kvm");
    let functions = fs::read_to_string("/proc/cpuinfo").unwrap();
    kvm.is_ok() && functions.split_whitespace().any(|word| word == name)
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn kernel_uses_all_protection_that_the_processor_has() {
    let mut system = System::start(Firmware::Bios);
    // QEMU can calculate these three without KVM.
    let line = system.wait_for("protection: SMEP SMAP UMIP");
    for (name, name_in_linux) in [("PCID", "pcid"), ("IBPB", "ibpb")] {
        let expected = processor_has(name_in_linux);
        assert_eq!(line.contains(name), expected, "{name} in: {line}");
    }
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn message_and_its_answer_need_little_time() {
    let mut system = System::start_program_test("message-time");
    println!("{}", system.wait_for("message and answer: "));
    println!("{}", system.wait_for("kernel call: "));
    system.wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn launcher_starts_the_disk_driver() {
    for firmware in [Firmware::Uefi, Firmware::Bios] {
        let mut system = System::start(firmware);
        system.wait_for("program 2: the disk has 262144 blocks");
        system.wait_for("asker stopped");
        system.runs_without_error();
        let log = system.log.join("\n");
        assert!(!log.contains("restart"), "{log}");
    }
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn data_on_the_disk_is_there_after_a_restart() {
    let mut system = System::start_program_test("disk-write");
    system.wait_for("the data is safe on the disk");
    system.wait_for("TEST PASSED");

    // Linux finds the numbers at the same places. The block 1002 is the third
    // one of a request.
    let disk = File::open(system.folder.join("disk.img")).unwrap();
    for block in [0_u64, 1002, 1258, 262_143] {
        let mut number = [0; 8];
        disk.read_exact_at(&mut number, block * 4096 + 8 * 5)
            .unwrap();
        assert_eq!(u64::from_le_bytes(number), 1 << 48 | block << 9 | 5);
    }

    let mut system = system.restart(Content::ProgramTest("disk-read"));
    system.wait_for("read 256 blocks at block 1000: correct");
    system.wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn disk_has_the_data_of_the_last_write() {
    System::start_program_test("disk-random").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn disk_driver_refuses_wrong_messages() {
    System::start_program_test("disk-wrong-messages").wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn error_of_the_disk_goes_to_the_user_of_the_driver() {
    let folder = folder();
    let errors = folder.join("errors.conf");
    // Each flush and each read of the sector 40,000 fails. That is in the block
    // 5,000.
    let error = "[inject-error]\nevent = \"none\"\nerrno = \"5\"\nonce = \"off\"\n";
    let settings =
        format!("{error}iotype = \"flush\"\n{error}iotype = \"read\"\nsector = \"40000\"\n");
    fs::write(&errors, settings).unwrap();
    let disk = folder.join("disk.img");
    let disk = format!("blkdebug:{}:{}", errors.display(), disk.display());
    let test = Content::ProgramTest("disk-errors");
    let mut system = System::start_with_disk(Firmware::Bios, test, Path::new(&disk), &[]);
    system.wait_for("flush: ");
    system.wait_for("read: ");
    system.wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn other_programs_work_while_the_disk_does_a_request() {
    // QEMU gives 4 MiB each second, so a read of 1 MiB needs 250 ms.
    let slow = ["-set", "drive.store.throttling.bps-read=4194304"];
    let test = Content::ProgramTest("disk-and-programs");
    let mut system = System::start_image(Firmware::Bios, test, &slow);
    println!("{}", system.wait_for("the program counted"));
    system.wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn disk_works_when_no_memory_is_free() {
    // One program can use all memory of this small machine.
    let test = Content::ProgramTest("disk-full-memory");
    let mut system = System::start_image(Firmware::Bios, test, &["-m", "64M"]);
    system.wait_for("TEST PASSED");
}

/// A disk that has only the interface from before version 1 of virtio.
const OLD_DISK: [&str; 2] = ["-global", "virtio-blk-pci.disable-modern=on"];

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn user_of_a_driver_that_stopped_gets_an_error() {
    let test = Content::ProgramTest("disk-stopped");
    let mut system = System::start_image(Firmware::Bios, test, &OLD_DISK);
    system.wait_for("the disk driver stops: the device has no registers for virtio 1");
    system.wait_for("TEST PASSED");
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn launcher_shows_that_the_disk_driver_cannot_start() {
    let mut system = System::start_image(Firmware::Bios, Content::System, &OLD_DISK);
    system.wait_for("the disk driver stops: the device has no registers for virtio 1");
    system.wait_for(
        "program 1: disk-driver stopped: it finished with the result 1. Quipu needs a restart.",
    );
}

#[test]
#[ignore = "starts QEMU: use `cargo xtask test`"]
fn driver_that_fails_does_not_stop_the_kernel() {
    let mut system = System::start_image(Firmware::Uefi, Content::BrokenDriver, &[]);
    // Lines of the launcher and of the two programs can come in any order.
    let line = system.wait_for("program 1: disk-driver stopped: it wrote to memory");
    assert!(line.ends_with(". Quipu needs a restart."), "{line}");
    system.wait_for("asker stopped: it finished with the result 0");
    system.runs_without_error();
}
