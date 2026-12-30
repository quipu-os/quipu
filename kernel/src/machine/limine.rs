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

use kernel_logic::kernel::{StartError as LauncherError, StartFile, StartImage, StartScreen};
use kernel_logic::pages::{PAGE_SIZE, Page};
use messages::start::{COMMAND_LINE_SIZE, FILES, InfoError, NAME_SIZE, Screen};

use super::StartError;
use super::processor::address;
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

#[repr(C)]
struct CommandLine {
    revision: u64,
    text: *const c_char,
}

#[used]
#[unsafe(link_section = ".requests")]
static COMMAND_LINE: Request<CommandLine> =
    Request::new(0x4b16_1536_e598_651e, 0xb390_ad4a_2f1f_303a);

#[repr(C)]
struct Modules {
    revision: u64,
    count: u64,
    files: *const *const Module,
}

/// The start of the structure for a file. The kernel does not use the rest.
#[repr(C)]
struct Module {
    revision: u64,
    address: *const u8,
    size: u64,
    path: *const c_char,
}

#[used]
#[unsafe(link_section = ".requests")]
static MODULES: Request<Modules> = Request::new(0x3e7e_2797_02be_32af, 0xca1c_4f3b_d128_0cee);

#[repr(C)]
struct Screens {
    revision: u64,
    count: u64,
    forms: *const *const ScreenForm,
}

/// The start of the structure for a screen. The kernel does not use the rest.
#[repr(C)]
struct ScreenForm {
    address: *const u8,
    width: u64,
    height: u64,
    pitch: u64,
    bits: u16,
    kind: u8,
    red_size: u8,
    red: u8,
    green_size: u8,
    green: u8,
    blue_size: u8,
    blue: u8,
}

/// The kind of a screen with a number for each color.
const RGB: u8 = 1;

#[used]
#[unsafe(link_section = ".requests")]
static SCREENS: Request<Screens> = Request::new(0x9d58_27dc_d881_dd75, 0xa314_8604_f6fa_b11b);

/// A text in the memory of the kernel. The text of Limine is in memory that
/// gets a new use.
struct Text<const SIZE: usize> {
    bytes: [u8; SIZE],
    size: usize,
}

impl<const SIZE: usize> Text<SIZE> {
    const EMPTY: Self = Self {
        bytes: [0; SIZE],
        size: 0,
    };

    fn new(text: &str) -> Result<Self, StartError> {
        let mut bytes = [0; SIZE];
        let place = bytes.get_mut(..text.len());
        place
            .ok_or(StartError::Launcher(LauncherError::BadImage(
                InfoError::TooLarge,
            )))?
            .copy_from_slice(text.as_bytes());
        Ok(Self {
            bytes,
            size: text.len(),
        })
    }

    fn text(&self) -> &str {
        let bytes = self.bytes.get(..self.size).unwrap_or_default();
        str::from_utf8(bytes).unwrap_or_default()
    }
}

struct StoredFile {
    name: Text<NAME_SIZE>,
    /// The physical address.
    start: u64,
    size: u64,
}

impl StoredFile {
    const EMPTY: Self = Self {
        name: Text::EMPTY,
        start: 0,
        size: 0,
    };
}

/// The files of the start image, the screen and the command line.
pub(super) struct StartFiles {
    files: [StoredFile; FILES],
    count: usize,
    screen: Option<StartScreen>,
    command_line: Text<COMMAND_LINE_SIZE>,
}

impl StartFiles {
    /// Copies the answers of Limine. The caller must do this before the kernel
    /// uses the memory that contains them.
    pub(super) fn read() -> Result<Self, StartError> {
        let offset = direct_map_offset()?;
        let mut start = Self {
            files: [const { StoredFile::EMPTY }; FILES],
            count: 0,
            screen: screen(offset),
            command_line: Text::EMPTY,
        };
        // SAFETY: The reference ends with this function.
        if let Some(line) = unsafe { COMMAND_LINE.answer() } {
            // SAFETY: The text ends with this function.
            start.command_line = Text::new(unsafe { text(line.text) })?;
        }
        // SAFETY: The reference ends with this function.
        let Some(modules) = (unsafe { MODULES.answer() }) else {
            return Ok(start);
        };
        let count = usize::try_from(modules.count).unwrap_or(usize::MAX);
        for index in 0..count {
            // SAFETY: The list has `count` entries.
            let entry = unsafe { modules.files.add(index) };
            // SAFETY: Limine wrote the address of each entry.
            let entry = unsafe { entry.read() };
            // SAFETY: The address points to a correct entry.
            let module = unsafe { &*entry };
            // SAFETY: The text ends with this function.
            let path = unsafe { text(module.path) };
            let place = start.files.get_mut(index);
            *place.ok_or(StartError::Launcher(LauncherError::BadImage(
                InfoError::TooLarge,
            )))? = StoredFile {
                name: Text::new(path.rsplit('/').next().unwrap_or(path))?,
                start: address(module.address).wrapping_sub(offset),
                size: module.size,
            };
            start.count = index.saturating_add(1);
        }
        Ok(start)
    }

    /// Returns the physical memory of each file. The last page of a file has no
    /// other data.
    pub(super) fn memory(&self) -> impl Iterator<Item = Range<u64>> + Clone {
        self.files.iter().take(self.count).map(|file| {
            let end = file.start.saturating_add(file.size);
            file.start..end.next_multiple_of(PAGE_SIZE)
        })
    }

    /// Returns all that the launcher gets.
    pub(super) fn image(&self) -> StartImage<'_, impl Iterator<Item = StartFile<'_>> + Clone> {
        StartImage {
            files: self.files.iter().take(self.count).map(|file| StartFile {
                name: file.name.text(),
                start: Page::with(file.start),
                size: file.size,
            }),
            screen: self.screen,
            command_line: self.command_line.text(),
        }
    }

    /// Returns the command line of the kernel.
    #[cfg(feature = "tests")]
    pub(super) fn command_line(&self) -> &str {
        self.command_line.text()
    }
}

/// Returns the first screen, when a program can draw on it: each point has 32
/// bits, and each color has 8 of them.
fn screen(offset: u64) -> Option<StartScreen> {
    // SAFETY: The reference ends with this function.
    let screens = unsafe { SCREENS.answer() }?;
    if screens.count == 0 {
        return None;
    }
    // SAFETY: The list has at least one entry.
    let form = unsafe { screens.forms.read() };
    // SAFETY: Limine wrote the address of a correct entry.
    let form = unsafe { &*form };
    let sizes = [form.red_size, form.green_size, form.blue_size];
    if form.kind != RGB || form.bits != 32 || sizes != [8; 3] {
        return None;
    }
    Some(StartScreen {
        address: address(form.address).wrapping_sub(offset),
        form: Screen {
            width: form.width,
            height: form.height,
            pitch: form.pitch,
            offset: 0,
            bits: 32,
            colors: [form.red, form.green, form.blue],
        },
    })
}

/// Returns a text of Limine. A text that is not UTF-8 is empty.
///
/// # Safety
///
/// The pointer must be from Limine. The text is in memory that the kernel uses
/// again after the start, and the caller must not keep it until then.
unsafe fn text<'start>(text: *const c_char) -> &'start str {
    // SAFETY: Limine gives a text that ends with a zero.
    unsafe { CStr::from_ptr(text) }.to_str().unwrap_or_default()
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
    // SAFETY: The text ends with this function.
    let name = unsafe { text(loader.name) };
    // SAFETY: The text ends with this function.
    let version = unsafe { text(loader.version) };
    log!("started by {name} {version} with {firmware}");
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
