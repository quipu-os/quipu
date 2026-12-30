// SPDX-License-Identifier: GPL-3.0-or-later

//! The driver of the virtio disk. `messages::disk` has its messages.
//!
//! Its accesses are: 1 the port for the messages, 2 the device right, 3 the log
//! right.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mod disk_driver {
    use core::convert::Infallible;

    use driver_logic::disk::Disk;
    use driver_logic::virtio::DriverError;
    use drivers::hardware::Hardware;
    use program::messages::call::Index;
    use program::{line, receive, use_log};

    program::start!(main);

    const PORT: Index = Index::FIRST;
    const DEVICE_RIGHT: Index = Index::FIRST.after(1);
    const LOG: Index = Index::FIRST.after(2);

    fn main(_: u64) -> u32 {
        use_log(LOG);
        let Err(error) = run();
        line!("the disk driver stops: {error}");
        1
    }

    fn run() -> Result<Infallible, DriverError> {
        let mut disk = Disk::start(Hardware::new(DEVICE_RIGHT)?)?;
        line!("the disk has {} blocks", disk.blocks());
        let mut answer = None;
        loop {
            let (message, received) = receive(PORT, answer)?;
            answer = match received.answer {
                Some(access) => Some((access, disk.answer(message)?)),
                // A notice is not a request, and it has no answer.
                None => None,
            };
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {
    println!("This program runs only in Quipu OS. Use: cargo xtask run");
}
