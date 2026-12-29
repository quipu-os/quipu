// SPDX-License-Identifier: GPL-3.0-or-later

//! The interface to the bootloader Limine.
//!
//! The kernel file contains requests. Limine finds them by their numbers, and
//! writes the address of an answer into each one before it starts the kernel.
//! The protocol is at
//! <https://github.com/Limine-Bootloader/limine-protocol/blob/trunk/PROTOCOL.md>.

use core::cell::UnsafeCell;
use core::ffi::{CStr, c_char};
use core::ptr;

use super::StartError;
use super::serial::log;

/// The version of the protocol that the kernel uses.
const PROTOCOL: u64 = 6;

#[repr(C)]
struct Request<T> {
    number: [u64; 4],
    revision: u64,
    answer: UnsafeCell<*const T>,
}

// SAFETY: Only Limine writes the cell, before the kernel starts.
unsafe impl<T> Sync for Request<T> {}

impl<T> Request<T> {
    const fn new(third: u64, fourth: u64) -> Self {
        Self {
            number: [0xc7b1_dd30_df4c_8b88, 0x0a82_e883_a194_f07b, third, fourth],
            revision: 0,
            answer: UnsafeCell::new(ptr::null()),
        }
    }

    /// Returns the answer of Limine.
    ///
    /// # Safety
    ///
    /// The answer is in memory that the kernel uses again after the start. The
    /// caller must not keep the reference until then.
    unsafe fn answer<'start>(&self) -> Option<&'start T> {
        // SAFETY: The cell is a part of `self`. The compiler does not know
        // that Limine changed it, so the read must be volatile.
        let answer = unsafe { self.answer.get().read_volatile() };
        // SAFETY: Limine wrote null, or the address of a correct answer.
        unsafe { answer.as_ref() }
    }
}

/// The mark for the start of the requests.
#[used]
#[unsafe(link_section = ".requests_start")]
static START: [u64; 4] = [
    0xf6b8_f4b3_9de7_d1ae,
    0xfab9_1a69_40fc_b9cf,
    0x785c_6ed0_15d3_e316,
    0x181e_920a_7852_b9d9,
];

/// The mark for the end of the requests.
#[used]
#[unsafe(link_section = ".requests_end")]
static END: [u64; 2] = [0xadc0_e053_1bb1_0d03, 0x9572_709f_3176_4c62];

/// The version of the protocol. Limine changes the last number to 0 when it
/// supports this version.
#[repr(transparent)]
struct Protocol(UnsafeCell<[u64; 3]>);

// SAFETY: Only Limine writes the cell, before the kernel starts.
unsafe impl Sync for Protocol {}

#[used]
#[unsafe(link_section = ".requests")]
static SUPPORTED: Protocol = Protocol(UnsafeCell::new([
    0xf956_2b2d_5c95_a6c8,
    0x6a7b_3849_4453_6bdc,
    PROTOCOL,
]));

#[repr(C)]
struct Loader {
    revision: u64,
    name: *const c_char,
    version: *const c_char,
}

#[repr(C)]
struct FirmwareType {
    revision: u64,
    number: u64,
}

#[used]
#[unsafe(link_section = ".requests")]
static LOADER: Request<Loader> = Request::new(0xf550_38d8_e2a1_202f, 0x2794_26fc_f5f5_9740);

#[used]
#[unsafe(link_section = ".requests")]
static FIRMWARE: Request<FirmwareType> = Request::new(0x8c2f_75d9_0bef_28a8, 0x7045_a468_8eac_00c3);

/// Checks that Limine supports the protocol of the kernel. Without this, the
/// answers can have a different meaning.
pub(super) fn check() -> Result<(), StartError> {
    // SAFETY: The cell is a part of a static. The compiler does not know that
    // Limine changed it, so the read must be volatile.
    let [_, _, version] = unsafe { SUPPORTED.0.get().read_volatile() };
    if version == 0 {
        Ok(())
    } else {
        Err(StartError::OldLimine)
    }
}

/// Writes the version of Limine and the type of the firmware to the log.
pub(super) fn log_loader() -> Result<(), StartError> {
    // SAFETY: The references end with this function.
    let loader = unsafe { LOADER.answer() }.ok_or(StartError::NoAnswer("bootloader"))?;
    // SAFETY: The references end with this function.
    let firmware = unsafe { FIRMWARE.answer() }.ok_or(StartError::NoAnswer("firmware"))?;
    let firmware = match firmware.number {
        0 => "BIOS",
        1 | 2 => "UEFI",
        _ => "unknown firmware",
    };
    // SAFETY: Limine gives a text that ends with a zero.
    let name = unsafe { CStr::from_ptr(loader.name) };
    // SAFETY: Limine gives a text that ends with a zero.
    let version = unsafe { CStr::from_ptr(loader.version) };
    log!(
        "started by {} {} with {firmware}",
        name.to_str().unwrap_or("?"),
        version.to_str().unwrap_or("?")
    );
    Ok(())
}
