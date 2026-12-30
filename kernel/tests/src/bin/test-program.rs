// SPDX-License-Identifier: GPL-3.0-or-later

//! The program that `test-launcher` starts. Its start number says what it does.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![cfg_attr(
    target_os = "none",
    expect(
        unsafe_code,
        clippy::unwrap_used,
        clippy::arithmetic_side_effects,
        reason = "the test stops when something is wrong"
    )
)]

#[cfg(target_os = "none")]
mod test_program {
    use core::arch::{asm, naked_asm};
    use core::ptr;
    use core::sync::atomic::{AtomicU64, Ordering};

    use kernel_tests::{BAD_STACK, MARK, Role, SHARED_NUMBER};
    use program::messages::call::{
        CallError, Index, Level, Message, PAGE_SIZE, Registers, Request, Rights, Use,
    };
    use program::{
        access_drop, memory_map, memory_new, memory_unmap, raw_call, receive, send, time,
    };

    program::start!(main);

    const FIRST: Index = Index::FIRST;
    /// An address that the program file does not use.
    const FREE: u64 = 0x1000_0000;

    /// Each program has its own copy of this number at the same address.
    static OWN: AtomicU64 = AtomicU64::new(0);

    fn main(start: u64) -> u32 {
        let number = u32::try_from(start >> 8).unwrap();
        // The program file has zeros here, also when a different program had the
        // same place before.
        assert_eq!(OWN.swap(start, Ordering::Relaxed), 0);
        assert_eq!(data_segment(), 0, "it is from a different program");
        let role = Role::ALL
            .into_iter()
            .find(|role| role.start_number(number) == start);
        let result = match role.unwrap() {
            Role::Stop => number,
            Role::Answer => answer(),
            Role::Send => send_messages(number),
            Role::Count => count(number),
            Role::TakeMemory => take_memory(),
            Role::NoAccess => call_without_access(),
            Role::KeepRegisters => {
                // SAFETY: The function restores the registers that a function
                // has to restore.
                unsafe { keep_registers(time().0 + u64::from(number) * 1_000_000) }
            }
            Role::Fail => fail(number),
            Role::FindMark => find_mark(),
            Role::ReadShared => read_shared(),
            Role::KeepKernelBusy => loop {
                access_drop(memory_new(4 << 20).unwrap()).unwrap();
            },
        };
        assert_eq!(OWN.load(Ordering::Relaxed), start);
        result
    }

    /// Answers each message with its numbers plus 1, and gives the access back.
    fn answer() -> u32 {
        let mut answer = None;
        loop {
            let (message, received) = receive(FIRST, answer).unwrap();
            let numbers = message.numbers.map(|number| number.wrapping_add(1));
            let message = Message { numbers, ..message };
            answer = received.answer.map(|access| (access, message));
        }
    }

    fn send_messages(count: u32) -> u32 {
        let mut mistakes = 0;
        for number in 0..u64::from(count) {
            let numbers = [number, number * 3, u64::MAX, 1 << 63];
            let expected = [number + 1, number * 3 + 1, 0, (1 << 63) + 1];
            let answer = send(FIRST, Message::new(numbers));
            mistakes += u32::from(answer != Ok(Message::new(expected)));
        }
        mistakes
    }

    fn count(place: u32) -> ! {
        let counter = map_shared(Use::ReadWrite)
            .unwrap()
            .wrapping_add(usize::try_from(place).unwrap());
        loop {
            // SAFETY: The memory stays at this address, and the other programs
            // use it only with atomic operations.
            unsafe { AtomicU64::from_ptr(counter) }.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Puts the page of access 1 at an address.
    fn map_shared(usage: Use) -> Result<*mut u64, CallError> {
        let address = match usage {
            Use::Read => FREE,
            _ => FREE + 0x10_0000,
        };
        // SAFETY: No other code uses the address.
        unsafe { memory_map(FIRST, address, 0, PAGE_SIZE, usage) }?;
        Ok(ptr::with_exposed_provenance_mut(
            usize::try_from(address).unwrap(),
        ))
    }

    fn read_shared() -> u32 {
        let shared = map_shared(Use::Read).unwrap();
        // SAFETY: The memory stays at this address.
        let number = unsafe { shared.read_volatile() };
        let mut mistakes = u32::from(number != SHARED_NUMBER);
        for usage in [Use::ReadWrite, Use::ReadRun] {
            mistakes += u32::from(map_shared(usage) != Err(CallError::NoAccess));
        }
        mistakes
    }

    /// Returns the number of pages that this program can have.
    fn take_memory() -> u32 {
        let mut pages = 0;
        // Small pieces fill the places that large pieces leave. There are only
        // 128 pieces, so the first ones are as large as possible.
        for size in [4096, 512, 64, 8, 1] {
            while memory_new(size * PAGE_SIZE).is_ok() {
                pages += u32::try_from(size).unwrap();
            }
        }
        pages
    }

    /// Tries each call that needs an access, with places of the table that are
    /// empty, and with numbers that are not a place.
    fn call_without_access() -> u32 {
        let mut permitted = 0;
        for index in [1, 2, 200, 255] {
            let access = Index::new(index).unwrap();
            let message = Message::default();
            let (address, size, offset, mark) = (FREE, PAGE_SIZE, 0, 0);
            for request in [
                Request::Send {
                    connection: access,
                    message,
                },
                Request::Receive {
                    port: access,
                    answer: None,
                },
                Request::Notify {
                    connection: access,
                    number: 1,
                },
                Request::ConnectionNew { port: access, mark },
                Request::AccessCopy {
                    access,
                    rights: Rights::ALL,
                },
                Request::AccessDrop { access },
                Request::MemoryNew {
                    device: Some(access),
                    size,
                },
                Request::MemoryDevice {
                    device: access,
                    address: 0,
                    size: 0,
                },
                Request::MemoryMap {
                    memory: access,
                    address,
                    offset,
                    size,
                    usage: Use::Read,
                },
                Request::ProgramNew {
                    right: access,
                    file: access,
                    limit: 1 << 20,
                    port: access,
                    mark,
                },
                Request::ProgramGive {
                    program: access,
                    access,
                },
                Request::ProgramStart {
                    program: access,
                    level: Level::Service,
                    number: 0,
                },
                Request::ProgramStop { program: access },
                Request::InterruptNew {
                    device: access,
                    port: access,
                    mark,
                },
                Request::Timer {
                    port: access,
                    mark,
                    time: 0,
                },
                Request::Log {
                    right: access,
                    address: FREE,
                    size: 1,
                },
            ] {
                // Each call has this value in its place for the index too.
                for value in [u64::from(index), 0, 256 + u64::from(index), u64::MAX] {
                    let mut registers = request.registers();
                    if registers.rdi == u64::from(index) {
                        registers.rdi = value;
                    }
                    let is_memory = matches!(request, Request::MemoryNew { .. });
                    if is_memory && value == 0 {
                        // 0 asks for normal memory, which each program can have.
                        continue;
                    }
                    // SAFETY: The kernel refuses the call. If it does not, the
                    // test fails.
                    let result = unsafe { raw_call(registers) }.result(false);
                    permitted += u32::from(result != Err(CallError::NoAccess));
                }
            }
        }
        permitted
    }

    /// Looks for the mark of access 1 in all registers after each call, and
    /// tries to change it. The mark has these numbers in its two halves, so that
    /// no other value looks like it.
    fn find_mark() -> u32 {
        let mut found = 0;
        let copy = program::access_copy(FIRST, Rights::ALL).unwrap();
        for request in [
            Request::Send {
                connection: FIRST,
                message: Message::default(),
            },
            Request::Notify {
                connection: FIRST,
                number: 1,
            },
            Request::Send {
                connection: copy,
                message: Message::default(),
            },
            // It has no port, so it can make no connection with a new mark.
            Request::ConnectionNew {
                port: FIRST,
                mark: 1,
            },
        ] {
            // The register for the mark of `receive` is not free for a sender.
            let registers = Registers {
                r12: 0x7777,
                ..request.registers()
            };
            // SAFETY: These calls do not change the memory.
            let after = unsafe { raw_call(registers) };
            let Registers {
                rax,
                rdi,
                rsi,
                rdx,
                r8,
                r9,
                r10,
                r12,
            } = after;
            let values = [rax, rdi, rsi, rdx, r8, r9, r10, r12];
            // Also one half of the mark is too much.
            let half = |value: u64| value & 0xffff_ffff;
            let is_mark = |value: &u64| value >> 32 == MARK >> 32 || half(*value) == half(MARK);
            found += u32::from(values.iter().any(is_mark));
        }
        found += u32::from(program::connection_new(FIRST, 1) != Err(CallError::NoAccess));
        found
    }

    /// Returns an address in the code of this program.
    fn code() -> *mut u64 {
        let code: unsafe extern "C" fn(u64) -> u32 = keep_registers;
        #[expect(clippy::as_conversions, reason = "no other conversion exists")]
        let code = code as *mut u64;
        code
    }

    /// Does something that is not permitted. The test launcher has a list with
    /// the expected faults.
    #[expect(
        clippy::multiple_unsafe_ops_per_block,
        reason = "each call does only one of them"
    )]
    fn fail(number: u32) -> u32 {
        let pointer = |address| ptr::with_exposed_provenance_mut::<u64>(address);
        // SAFETY: Each of these stops the program. The kernel must not change.
        unsafe {
            match number {
                0 => _ = pointer(0).read_volatile(),
                1 => pointer(0x2000_0000).write_volatile(1),
                2 => code().write_volatile(1),
                3 => _ = pointer(0xffff_ffff_8000_0000).read_volatile(),
                4 => pointer(0xffff_8000_0010_0000).write_volatile(1),
                5 => {
                    static DATA: [u8; 1] = [0xc3]; // The instruction `ret`
                    asm!("call {}", in(reg) &raw const DATA);
                }
                6 => asm!("call {}", in(reg) 0xffff_ffff_8000_0000_u64),
                7 => asm!("mov rax, 1 << 63", "jmp rax", out("rax") _),
                8 => asm!("ud2"),
                9 => asm!("cli"),
                10 => asm!("out 0x80, al", in("al") 0_u8),
                11 => asm!("int 32"),
                12 => asm!(
                    "xor edx, edx",
                    "xor ecx, ecx",
                    "div ecx",
                    out("rax") _,
                    out("rdx") _,
                    out("rcx") _,
                ),
                13 => asm!("movaps xmm0, xmm1"),
                14 => asm!("mov cr3, {}", in(reg) 0_u64),
                15 => fill_stack(0),
                // The kernel must not use the stack of the program.
                16 => write_to_removed_memory(),
                17 => asm!("pushfq", "or qword ptr [rsp], 0x100", "popfq", "nop"),
                // The registers for numbers with a point, before SSE.
                18 => asm!("fninit"),
                BAD_STACK => asm!(
                    "mov rsp, 1 << 63",
                    "mov eax, 18",
                    "syscall",
                    "push rax",
                    options(noreturn)
                ),
                _ => {}
            }
        }
        0
    }

    fn write_to_removed_memory() {
        let memory = memory_new(PAGE_SIZE).unwrap();
        // SAFETY: No other code uses the address.
        unsafe { memory_map(memory, FREE, 0, PAGE_SIZE, Use::ReadWrite) }.unwrap();
        let page: *mut u64 = ptr::with_exposed_provenance_mut(usize::try_from(FREE).unwrap());
        // SAFETY: The memory is at this address.
        unsafe { page.write_volatile(1) }
        // SAFETY: Only the next line uses the memory, and it must fail.
        unsafe { memory_unmap(FREE, PAGE_SIZE) }.unwrap();
        // SAFETY: This stops the program, also when the processor has the
        // address in its cache.
        unsafe { page.write_volatile(1) }
    }

    /// Returns a segment register that the kernel must clear for each program.
    fn data_segment() -> u16 {
        let segment;
        // SAFETY: The instruction only reads the register.
        unsafe { asm!("mov {:x}, es", out(reg) segment, options(nomem, nostack)) }
        segment
    }

    /// Calls itself until the stack is full.
    fn fill_stack(depth: u64) {
        let place = core::hint::black_box([depth; 64]);
        if place[0] != u64::MAX {
            fill_stack(depth + 1);
        }
        core::hint::black_box(place);
    }

    /// Gives each register its own number, also the flags. Compares them again
    /// and again until the time `end`, with a kernel call between them.
    #[unsafe(naked)]
    unsafe extern "C" fn keep_registers(end: u64) -> u32 {
        naked_asm!(
            "push rbx",
            "push rbp",
            "push r12",
            "push r13",
            "push r14",
            "push r15",
            "push rdi",
            "mov eax, 0x1b", // The segment for the data of programs
            "mov es, eax",
            "2:",
            "mov ebx, 2",
            "mov ebp, 3",
            "mov r13d, 4",
            "mov r14d, 5",
            "mov r15d, 6",
            "mov r12d, 7",
            "mov ecx, 8",
            "mov r11d, 9",
            "mov edi, 10",
            "mov rsi, -1",
            "mov rdx, -2",
            "mov r8, -3",
            "mov r9, -4",
            "mov r10, -5",
            // Without a call for some time, only interrupts can change a
            // register.
            "mov eax, 200000",
            "stc",
            "3:",
            "dec eax", // It does not change the carry flag.
            "jnz 3b",
            "jnc 4f",
            "cmp rcx, 8",
            "jne 4f",
            "cmp r11, 9",
            "jne 4f",
            "cmp rdi, 10",
            "jne 4f",
            "cmp rsi, -1",
            "jne 4f",
            "cmp rdx, -2",
            "jne 4f",
            "cmp r8, -3",
            "jne 4f",
            "cmp r9, -4",
            "jne 4f",
            "cmp r10, -5",
            "jne 4f",
            "mov eax, 18", // The call `time`
            // Three flags that must not have an effect on the kernel: the
            // direction, the nested task and the check of the alignment.
            "pushfq",
            "or qword ptr [rsp], 0x44400",
            "popfq",
            "syscall",
            "pushfq",
            "pop rcx",
            "push 2",
            "popfq",
            "and ecx, 0x44400",
            "cmp ecx, 0x44400",
            "jne 4f",
            "test rax, rax",
            "jnz 4f",
            "cmp rbx, 2",
            "jne 4f",
            "cmp rbp, 3",
            "jne 4f",
            "cmp r13, 4",
            "jne 4f",
            "cmp r14, 5",
            "jne 4f",
            "cmp r15, 6",
            "jne 4f",
            "cmp r12, 7",
            "jne 4f",
            "cmp rdi, 10",
            "jne 4f",
            "test r8, r8",
            "jnz 4f",
            "test r9, r9",
            "jnz 4f",
            "test r10, r10",
            "jnz 4f",
            "cmp rsi, [rsp]",
            "jb 2b",
            "xor eax, eax",
            "jmp 5f",
            "4:",
            "mov eax, 1",
            "5:",
            "pop rdi",
            "pop r15",
            "pop r14",
            "pop r13",
            "pop r12",
            "pop rbp",
            "pop rbx",
            "ret",
        )
    }
}

#[cfg(not(target_os = "none"))]
fn main() {
    println!("This program runs only in Quipu OS. Use: cargo xtask test");
}
