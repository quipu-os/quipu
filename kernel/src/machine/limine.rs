// SPDX-License-Identifier: GPL-3.0-or-later

//! The interface to the bootloader Limine.
//!
//! The kernel file contains requests. Limine finds them by their numbers, and
//! writes the address of an answer into each one before it starts the kernel.
//! The protocol is at
//! <https://github.com/Limine-Bootloader/limine-protocol/blob/trunk/PROTOCOL.md>.

use core::cell::UnsafeCell;
use core::ffi::{CStr, c_char};
use core::ops::Range;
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

#[repr(C)]
struct CounterFrequency {
    revision: u64,
    counts_in_second: u64,
}

#[repr(C)]
struct DirectMap {
    revision: u64,
    offset: u64,
}

#[repr(C)]
struct KernelAddress {
    revision: u64,
    physical: u64,
    virtual_address: u64,
}

#[repr(C)]
struct MemoryList {
    revision: u64,
    count: u64,
    entries: *const *const MemoryEntry,
}

/// The kind of a `MemoryEntry` that no program uses.
const USABLE: u64 = 0;
/// The kind of a `MemoryEntry` that Limine used for itself and its answers.
const RECLAIMABLE: u64 = 5;

#[repr(C)]
struct MemoryEntry {
    start: u64,
    length: u64,
    kind: u64,
}

#[used]
#[unsafe(link_section = ".requests")]
static LOADER: Request<Loader> = Request::new(0xf550_38d8_e2a1_202f, 0x2794_26fc_f5f5_9740);

#[used]
#[unsafe(link_section = ".requests")]
static FIRMWARE: Request<FirmwareType> = Request::new(0x8c2f_75d9_0bef_28a8, 0x7045_a468_8eac_00c3);

#[used]
#[unsafe(link_section = ".requests")]
static COUNTER_FREQUENCY: Request<CounterFrequency> =
    Request::new(0x10f2_ee1d_87d1_95e4, 0xf747_a2b7_8f6d_db31);

#[used]
#[unsafe(link_section = ".requests")]
static DIRECT_MAP: Request<DirectMap> = Request::new(0x48dc_f1cb_8ad2_b852, 0x6398_4e95_9a98_244b);

#[used]
#[unsafe(link_section = ".requests")]
static KERNEL_ADDRESS: Request<KernelAddress> =
    Request::new(0x71ba_7686_3cc5_5f63, 0xb264_4a48_c516_a487);

#[used]
#[unsafe(link_section = ".requests")]
static MEMORY: Request<MemoryList> = Request::new(0x67cf_3d9d_378a_806f, 0xe304_acdf_c50c_3c62);

#[cfg(feature = "tests")]
#[repr(C)]
struct CommandLine {
    revision: u64,
    text: *const c_char,
}

#[cfg(feature = "tests")]
#[used]
#[unsafe(link_section = ".requests")]
static COMMAND_LINE: Request<CommandLine> =
    Request::new(0x4b16_1536_e598_651e, 0xb390_ad4a_2f1f_303a);

/// Returns the command line of the kernel.
///
/// # Safety
///
/// The text is in memory that the kernel uses again after the start. The
/// caller must not keep it until then.
#[cfg(feature = "tests")]
pub(super) unsafe fn command_line<'start>() -> Option<&'start str> {
    // SAFETY: The caller has the same duty.
    let line = unsafe { COMMAND_LINE.answer() }?;
    // SAFETY: Limine gives a text that ends with a zero.
    unsafe { CStr::from_ptr(line.text) }.to_str().ok()
}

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

/// Returns how far the counter of the processor counts in one second.
pub(super) fn counter_frequency() -> Result<u64, StartError> {
    // SAFETY: The reference ends with this function.
    let answer = unsafe { COUNTER_FREQUENCY.answer() };
    answer
        .map(|answer| answer.counts_in_second)
        .ok_or(StartError::NoAnswer("counter frequency"))
}

/// Returns the distance between a physical address and the virtual address at
/// which the kernel can use it.
pub(super) fn direct_map_offset() -> Result<u64, StartError> {
    // SAFETY: The reference ends with this function.
    let answer = unsafe { DIRECT_MAP.answer() };
    answer
        .map(|answer| answer.offset)
        .ok_or(StartError::NoAnswer("direct map"))
}

/// Returns the distance between a virtual address in the kernel file and its
/// physical address.
pub(super) fn kernel_offset() -> Result<u64, StartError> {
    // SAFETY: The reference ends with this function.
    let answer = unsafe { KERNEL_ADDRESS.answer() };
    answer
        .map(|answer| answer.virtual_address.wrapping_sub(answer.physical))
        .ok_or(StartError::NoAnswer("kernel address"))
}

/// Physical memory that the kernel can use. It starts and ends at a page.
pub(super) struct MemoryPart {
    pub(super) range: Range<u64>,
    /// The part now contains the answers of Limine, and the memory map that the
    /// processor uses. It is free when the kernel does not need them any more.
    pub(super) free_later: bool,
}

/// Returns each part of the memory that the kernel can use.
///
/// # Safety
///
/// The list is in memory that is free later. The caller must not use the
/// iterator after the kernel took a page from this memory.
pub(super) unsafe fn memory<'start>()
-> Result<impl Iterator<Item = MemoryPart> + Clone + 'start, StartError> {
    // SAFETY: The caller has the same duty.
    let list: &'start MemoryList =
        unsafe { MEMORY.answer() }.ok_or(StartError::NoAnswer("memory"))?;
    let count = usize::try_from(list.count).unwrap_or(0);
    Ok((0..count).filter_map(|index| {
        // SAFETY: The list has `count` entries.
        let entry = unsafe { list.entries.add(index) };
        // SAFETY: Limine wrote the address of each entry.
        let entry = unsafe { entry.read() };
        // SAFETY: The address points to a correct entry.
        let entry = unsafe { entry.read() };
        let free_later = match entry.kind {
            USABLE => false,
            RECLAIMABLE => true,
            _ => return None,
        };
        let end = entry.start.saturating_add(entry.length);
        Some(MemoryPart {
            range: entry.start..end,
            free_later,
        })
    }))
}
