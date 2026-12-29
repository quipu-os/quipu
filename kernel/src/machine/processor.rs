// SPDX-License-Identifier: GPL-3.0-or-later

//! Single instructions of the processor.

use core::arch::asm;
use core::arch::x86_64::{__cpuid, _rdtsc};
use core::ptr;

/// Writes one byte to a port of a device.
///
/// # Safety
///
/// The device must permit this value in its state of now.
pub(super) unsafe fn write_port(port: u16, value: u8) {
    // SAFETY: The caller promises that the device permits the value.
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
    }
}

/// Reads one byte from a port of a device.
///
/// # Safety
///
/// A read can change the state of the device. The caller must expect this.
pub(super) unsafe fn read_port(port: u16) -> u8 {
    let value;
    // SAFETY: The caller expects the effect of the read.
    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags));
    }
    value
}

/// Writes 4 bytes to a port of a device.
///
/// # Safety
///
/// The device must permit this value in its state of now.
pub(super) unsafe fn write_port_32(port: u16, value: u32) {
    // SAFETY: The caller promises that the device permits the value.
    unsafe {
        asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack, preserves_flags));
    }
}

/// Reads 4 bytes from a port of a device.
///
/// # Safety
///
/// A read can change the state of the device. The caller must expect this.
pub(super) unsafe fn read_port_32(port: u16) -> u32 {
    let value;
    // SAFETY: The caller expects the effect of the read.
    unsafe {
        asm!("in eax, dx", in("dx") port, out("eax") value, options(nomem, nostack, preserves_flags));
    }
    value
}

/// Stops the processor. Only a restart of the machine ends this state.
pub(super) fn stop() -> ! {
    loop {
        // SAFETY: Without interrupts, nothing runs after `hlt`, so no other
        // code can depend on the state of the processor.
        unsafe { asm!("cli", "hlt", options(nomem, nostack)) }
    }
}

/// Reads the counter of the processor (TSC). It counts with one fixed speed.
pub(super) fn counter() -> u64 {
    // SAFETY: Each processor with 64 bits has this instruction.
    unsafe { _rdtsc() }
}

/// Reads a register of the processor (MSR).
///
/// # Safety
///
/// The processor must have this register.
pub(super) unsafe fn read_register(number: u32) -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: The caller promises that the register exists.
    unsafe {
        asm!("rdmsr", in("ecx") number, out("eax") low, out("edx") high, options(nomem, nostack, preserves_flags));
    }
    u64::from(high) << 32 | u64::from(low)
}

/// Writes a register of the processor (MSR).
///
/// # Safety
///
/// The processor must have this register and permit this value, and the effect
/// must not break other code of the kernel.
pub(super) unsafe fn write_register(number: u32, value: u64) {
    let [low, high] = [value & 0xffff_ffff, value >> 32];
    // SAFETY: The caller promises that the value is correct.
    unsafe {
        asm!("wrmsr", in("ecx") number, in("rax") low, in("rdx") high, options(nostack, preserves_flags));
    }
}

/// Permits interrupts, waits for one, and then forbids them again. An
/// interrupt that comes before the wait also ends it.
pub(super) fn wait_for_interrupt() {
    // SAFETY: The kernel has code for each interrupt. The processor permits the
    // first interrupt only after the instruction that follows `sti`.
    unsafe { asm!("sti", "hlt", "cli", options(nostack)) }
}

/// Returns if a page of the memory map can forbid that its data runs as code
/// (NX).
pub(super) fn can_protect_data() -> bool {
    __cpuid(0x8000_0001).edx & 1 << 20 != 0
}

/// Returns the address that the last page fault tried to use.
pub(super) fn page_fault_address() -> u64 {
    let address;
    // SAFETY: A read of this register has no effect.
    unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags)) }
    address
}

/// Returns the address that a pointer has, as the processor uses it.
#[expect(
    clippy::as_conversions,
    reason = "an address of this processor has 64 bits"
)]
pub(super) fn address<T>(pointer: *const T) -> u64 {
    pointer.addr() as u64
}

/// Returns the pointer to an address.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "an address of this processor has 64 bits"
)]
pub(super) fn pointer<T>(address: u64) -> *mut T {
    ptr::with_exposed_provenance_mut(address as usize)
}

/// Makes the processor use a different memory map. `value` is the value for its
/// register: the address of the top table, and the bits for the address cache.
///
/// # Safety
///
/// The map must have all code and data that the kernel uses after this, at the
/// same addresses as before.
pub(super) unsafe fn use_map(value: u64) {
    // SAFETY: The caller promises that the new map has the necessary memory.
    unsafe {
        asm!("mov cr3, {}", in(reg) value, options(nostack, preserves_flags));
    }
}

/// Removes one address from the address cache of the processor.
pub(super) fn forget_address(address: u64) {
    // SAFETY: The processor reads the map again at the next use of the address.
    unsafe { asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags)) }
}

/// Reads the register with the basic functions of the processor (CR0).
pub(super) fn basic_control() -> u64 {
    let value;
    // SAFETY: A read of this register has no effect.
    unsafe { asm!("mov {}, cr0", out(reg) value, options(nomem, nostack, preserves_flags)) }
    value
}

/// Writes the register with the basic functions of the processor (CR0).
///
/// # Safety
///
/// The change must not break the code of the kernel.
pub(super) unsafe fn set_basic_control(value: u64) {
    // SAFETY: The caller promises that the value is correct.
    unsafe { asm!("mov cr0, {}", in(reg) value, options(nostack, preserves_flags)) }
}

/// Reads the register with the other functions of the processor (CR4).
pub(super) fn control() -> u64 {
    let value;
    // SAFETY: A read of this register has no effect.
    unsafe { asm!("mov {}, cr4", out(reg) value, options(nomem, nostack, preserves_flags)) }
    value
}

/// Writes the register with the other functions of the processor (CR4).
///
/// # Safety
///
/// The processor must have each function, and the change must not break the code
/// of the kernel.
pub(super) unsafe fn set_control(value: u64) {
    // SAFETY: The caller promises that the value is correct.
    unsafe { asm!("mov cr4, {}", in(reg) value, options(nostack, preserves_flags)) }
}

/// Forbids that the kernel uses the memory of a program by mistake. A program
/// can switch this protection off with a flag, which stays until this function.
///
/// # Safety
///
/// The processor must have this protection (SMAP).
pub(super) unsafe fn protect_program_memory() {
    // SAFETY: The caller promises that the instruction exists.
    unsafe { asm!("clac", options(nomem, nostack)) }
}

/// Puts zero into the four registers for data segments. The processor does not
/// use them, but a program can write and read them.
pub(super) fn clear_data_segments() {
    // SAFETY: With 64 bits, the processor accepts 0 in these registers, and the
    // kernel does not use them.
    unsafe {
        asm!(
            "mov ds, {zero:x}", "mov es, {zero:x}", "mov fs, {zero:x}", "mov gs, {zero:x}",
            zero = in(reg) 0,
            options(nomem, nostack, preserves_flags),
        );
    }
}

/// Returns the physical address of the top table of the memory map.
#[cfg(feature = "tests")]
pub(super) fn map_address() -> u64 {
    let map: u64;
    // SAFETY: A read of this register has no effect.
    unsafe { asm!("mov {}, cr3", out(reg) map, options(nomem, nostack, preserves_flags)) }
    map & 0x000f_ffff_ffff_f000
}
