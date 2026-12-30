// SPDX-License-Identifier: MIT OR Apache-2.0

//! A function for each kernel call. `messages::call::Request` describes them.

#![expect(unsafe_code, reason = "a kernel call is an instruction")]

use core::arch::asm;

use messages::call::{
    CallError, Index, Level, Message, Output, Received, Registers, Request, Rights, Use,
};

/// Does a kernel call with any values in the registers, and returns the
/// registers after it. The other functions of this library are easier to use.
///
/// # Safety
///
/// A call can change the memory at an address. The caller must know that no
/// other code uses this address.
#[must_use]
pub unsafe fn raw_call(registers: Registers) -> Registers {
    let mut after = registers;
    // SAFETY: The kernel changes only these registers, `rcx` and `r11`. The
    // caller promises that the effect on the memory is correct.
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") after.rax,
            inlateout("rdi") after.rdi,
            inlateout("rsi") after.rsi,
            inlateout("rdx") after.rdx,
            inlateout("r8") after.r8,
            inlateout("r9") after.r9,
            inlateout("r10") after.r10,
            inlateout("r12") after.r12,
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack),
        );
    }
    after
}

/// Does a call that does not change the memory of this program.
fn call(request: Request) -> Result<Output, CallError> {
    let is_receive = matches!(request, Request::Receive { .. });
    // SAFETY: Only the callers of `memory_map` and `memory_unmap` use this
    // function for a call that changes the memory, and they have the duty.
    unsafe { raw_call(request.registers()) }.result(is_receive)
}

/// Returns the access that a call always gives.
fn access(output: Output) -> Result<Index, CallError> {
    output.message.access.ok_or(CallError::NoAccess)
}

/// Sends a message and waits for the answer.
///
/// # Errors
///
/// `OtherStopped` when the receiver went away. See [`Request::Send`].
pub fn send(connection: Index, message: Message) -> Result<Message, CallError> {
    let request = Request::Send {
        connection,
        message,
    };
    call(request).map(|output| output.message)
}

/// Gives an answer, if there is one, and waits for the next message.
///
/// # Errors
///
/// See [`Request::Receive`].
pub fn receive(
    port: Index,
    answer: Option<(Index, Message)>,
) -> Result<(Message, Received), CallError> {
    let output = call(Request::Receive { port, answer })?;
    let received = output.received.ok_or(CallError::BadArgument)?;
    Ok((output.message, received))
}

/// Sends a notice and does not wait.
///
/// # Errors
///
/// See [`Request::Notify`].
pub fn notify(connection: Index, number: u64) -> Result<(), CallError> {
    call(Request::Notify { connection, number }).map(drop)
}

/// Stops this program. The result 0 is good.
pub fn stop(result: u32) -> ! {
    loop {
        // This call does not come back.
        let _ = call(Request::Stop { result });
    }
}

/// Makes a port.
///
/// # Errors
///
/// See [`Request::PortNew`].
pub fn port_new() -> Result<Index, CallError> {
    call(Request::PortNew).and_then(access)
}

/// Makes a connection to a port. The receiver sees this mark on each message.
///
/// # Errors
///
/// See [`Request::ConnectionNew`].
pub fn connection_new(port: Index, mark: u64) -> Result<Index, CallError> {
    call(Request::ConnectionNew { port, mark }).and_then(access)
}

/// Makes a copy of an access. The copy of an access to memory can have fewer
/// rights.
///
/// # Errors
///
/// See [`Request::AccessCopy`].
pub fn access_copy(original: Index, rights: Rights) -> Result<Index, CallError> {
    let request = Request::AccessCopy {
        access: original,
        rights,
    };
    call(request).and_then(access)
}

/// Releases an access.
///
/// # Errors
///
/// See [`Request::AccessDrop`].
pub fn access_drop(access: Index) -> Result<(), CallError> {
    call(Request::AccessDrop { access }).map(drop)
}

/// Gets new pages, which contain zeros. `size` is in bytes.
///
/// # Errors
///
/// `NoMemory` at the limit of this program. See [`Request::MemoryNew`].
pub fn memory_new(size: u64) -> Result<Index, CallError> {
    call(Request::MemoryNew { device: None, size }).and_then(access)
}

/// Gets new pages in one piece for a device, and returns their physical address
/// too. The pages never become free memory, so a driver calls this at its start
/// and keeps them.
///
/// # Errors
///
/// See [`Request::MemoryNew`].
pub fn memory_new_for_device(device: Index, size: u64) -> Result<(Index, u64), CallError> {
    let device = Some(device);
    let output = call(Request::MemoryNew { device, size })?;
    let [address, ..] = output.message.numbers;
    Ok((access(output)?, address))
}

/// Gets the access to the registers of a device, and their size. With 0 for the
/// address and the size, it is the list of devices.
///
/// # Errors
///
/// See [`Request::MemoryDevice`].
pub fn memory_device(device: Index, address: u64, size: u64) -> Result<(Index, u64), CallError> {
    let output = call(Request::MemoryDevice {
        device,
        address,
        size,
    })?;
    let [size, ..] = output.message.numbers;
    Ok((access(output)?, size))
}

/// Puts a part of the memory at an address of this program.
///
/// # Safety
///
/// Other programs can change shared memory at any time, so the program must use
/// it only with volatile or atomic operations.
///
/// # Errors
///
/// See [`Request::MemoryMap`].
pub unsafe fn memory_map(
    memory: Index,
    address: u64,
    offset: u64,
    size: u64,
    usage: Use,
) -> Result<(), CallError> {
    let request = Request::MemoryMap {
        memory,
        address,
        offset,
        size,
        usage,
    };
    call(request).map(drop)
}

/// Removes the memory from an address of this program.
///
/// # Safety
///
/// The program must not use the memory at this address after the call.
///
/// # Errors
///
/// See [`Request::MemoryUnmap`].
pub unsafe fn memory_unmap(address: u64, size: u64) -> Result<(), CallError> {
    call(Request::MemoryUnmap { address, size }).map(drop)
}

/// What the kernel needs to make a program.
#[derive(Clone, Copy, Debug)]
pub struct NewProgram {
    /// The start right.
    pub right: Index,
    /// The access to the memory with the program file.
    pub file: Index,
    /// The memory limit in bytes.
    pub limit: u64,
    /// The port for the notice when the program stopped.
    pub port: Index,
    /// The mark of this notice.
    pub mark: u64,
}

/// Makes a program, which does not run yet.
///
/// # Errors
///
/// See [`Request::ProgramNew`].
pub fn program_new(new: NewProgram) -> Result<Index, CallError> {
    let NewProgram {
        right,
        file,
        limit,
        port,
        mark,
    } = new;
    let request = Request::ProgramNew {
        right,
        file,
        limit,
        port,
        mark,
    };
    call(request).and_then(access)
}

/// Gives an access to a program that did not start yet. Returns the index that
/// the access has there.
///
/// # Errors
///
/// See [`Request::ProgramGive`].
pub fn program_give(program: Index, access: Index) -> Result<Index, CallError> {
    let output = call(Request::ProgramGive { program, access })?;
    let [index, ..] = output.message.numbers;
    let index = u8::try_from(index).ok().and_then(Index::new);
    index.ok_or(CallError::NoAccess)
}

/// Starts a program. Its function `main` gets the number.
///
/// # Errors
///
/// See [`Request::ProgramStart`].
pub fn program_start(program: Index, level: Level, number: u64) -> Result<(), CallError> {
    let request = Request::ProgramStart {
        program,
        level,
        number,
    };
    call(request).map(drop)
}

/// Stops a program.
///
/// # Errors
///
/// See [`Request::ProgramStop`].
pub fn program_stop(program: Index) -> Result<(), CallError> {
    call(Request::ProgramStop { program }).map(drop)
}

/// Connects an interrupt to a port. Returns the address and the value that the
/// device must write for it.
///
/// # Errors
///
/// See [`Request::InterruptNew`].
pub fn interrupt_new(device: Index, port: Index, mark: u64) -> Result<(u64, u64), CallError> {
    let output = call(Request::InterruptNew { device, port, mark })?;
    let [address, value, ..] = output.message.numbers;
    Ok((address, value))
}

/// Returns the time since the start, and the time of the start in UTC since
/// 1970-01-01. Both are in nanoseconds.
#[must_use]
pub fn time() -> (u64, u64) {
    // The kernel gives no error for this call.
    let output = call(Request::Time).unwrap_or_default();
    let [now, start, ..] = output.message.numbers;
    (now, start)
}

/// Asks for a notice at this time since the start.
///
/// # Errors
///
/// See [`Request::Timer`].
pub fn timer(port: Index, mark: u64, time: u64) -> Result<(), CallError> {
    call(Request::Timer { port, mark, time }).map(drop)
}

/// Writes one line to the log. The macro `line!` is easier to use.
///
/// # Errors
///
/// See [`Request::Log`].
pub fn log(right: Index, text: &str) -> Result<(), CallError> {
    let request = Request::Log {
        right,
        address: address(text.as_ptr()),
        size: u64::try_from(text.len()).map_err(|_| CallError::BadArgument)?,
    };
    call(request).map(drop)
}

#[expect(
    clippy::as_conversions,
    reason = "an address of this processor has 64 bits"
)]
fn address(pointer: *const u8) -> u64 {
    pointer.expose_provenance() as u64
}
