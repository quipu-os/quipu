// SPDX-License-Identifier: GPL-3.0-or-later

//! The functions of the processor that protect the kernel and the programs from
//! each other.
//!
//! The kernel uses each function that the processor has. Without one of them, it
//! still works, but a mistake in the kernel or in the processor has less
//! protection.

use core::arch::x86_64::{__cpuid, __cpuid_count};
use core::fmt::{Display, Formatter, Result as FormatResult};

use kernel_logic::kernel::Run;
use kernel_logic::memory::ProgramId;
use kernel_logic::pages::Page;

use super::processor::{
    basic_control, clear_data_segments, control, protect_program_memory, set_basic_control,
    set_control, use_map, write_register,
};

/// In the register for basic functions: there is a coprocessor, the processor
/// gives an error when a program uses it, and the error for a task switch.
const COPROCESSOR: u64 = 1 << 1;
const NO_COPROCESSOR: u64 = 1 << 2;
const TASK_SWITCHED: u64 = 1 << 3;

/// In the register for the other functions.
const LARGE_REGISTERS: u64 = 1 << 9 | 1 << 10;
/// A program cannot read the addresses of the tables of the kernel (UMIP).
const HIDDEN_TABLES: u64 = 1 << 11;
/// The address cache can contain more than one memory map (PCID).
const CACHE_NUMBERS: u64 = 1 << 17;
const EXTENDED_REGISTERS: u64 = 1 << 18;
/// The kernel cannot run code of a program (SMEP).
const NO_RUN: u64 = 1 << 20;
/// The kernel cannot use the memory of a program (SMAP).
const NO_ACCESS: u64 = 1 << 21;

/// The register that makes the processor forget which way the branches of the
/// last program went (IBPB).
const PREDICTION: u32 = 0x49;
const FORGET: u64 = 1;

/// In the register for the memory map: the address cache keeps its entries.
const KEEP_CACHE: u64 = 1 << 63;

/// The functions that this processor has.
#[derive(Clone, Copy)]
pub(super) struct Protection {
    /// The bits for the register with the other functions.
    functions: u64,
    /// The processor can forget the branches of the last program (IBPB).
    forget_branches: bool,
}

impl Protection {
    /// Switches on all functions that the processor has.
    pub(super) fn start() -> Self {
        let mut functions = 0;
        let mut forget_branches = false;
        if __cpuid(1).ecx & 1 << 17 != 0 {
            functions |= CACHE_NUMBERS;
        }
        if __cpuid(0).eax >= 7 {
            let answer = __cpuid_count(7, 0);
            for (register, bit, function) in [
                (answer.ebx, 7, NO_RUN),
                (answer.ebx, 20, NO_ACCESS),
                (answer.ecx, 2, HIDDEN_TABLES),
            ] {
                if register & 1 << bit != 0 {
                    functions |= function;
                }
            }
            forget_branches = answer.edx & 1 << 26 != 0;
        }
        // The processors of AMD have a different bit for IBPB.
        if __cpuid(0x8000_0000).eax >= 0x8000_0008 {
            forget_branches |= __cpuid(0x8000_0008).ebx & 1 << 12 != 0;
        }

        // The kernel does not keep the large registers (x87, SSE and AVX) of a
        // program. Thus no program can use them, and none can read what a
        // different one left there.
        let basic = basic_control() & !(COPROCESSOR | TASK_SWITCHED) | NO_COPROCESSOR;
        // SAFETY: The compiler does not use these registers for the kernel.
        unsafe { set_basic_control(basic) }
        let value = control() & !(LARGE_REGISTERS | EXTENDED_REGISTERS) | functions;
        // SAFETY: The processor has each function. The kernel uses no memory of
        // a program at its address, and the map of now has the cache number 0.
        unsafe { set_control(value) }
        Self {
            functions,
            forget_branches,
        }
    }

    const fn has(self, function: u64) -> bool {
        self.functions & function != 0
    }

    /// The kernel starts to work for a program.
    pub(super) fn enter_kernel(self) {
        if self.has(NO_ACCESS) {
            // SAFETY: The processor has the protection.
            unsafe { protect_program_memory() }
        }
    }
}

impl Display for Protection {
    fn fmt(&self, formatter: &mut Formatter) -> FormatResult {
        let mut first = true;
        for (exists, name) in [
            (self.has(NO_RUN), "SMEP"),
            (self.has(NO_ACCESS), "SMAP"),
            (self.has(HIDDEN_TABLES), "UMIP"),
            (self.has(CACHE_NUMBERS), "PCID"),
            (self.forget_branches, "IBPB"),
        ] {
            if exists {
                let space = if first { "" } else { " " };
                write!(formatter, "{space}{name}")?;
                first = false;
            }
        }
        if first {
            formatter.write_str("none")?;
        }
        Ok(())
    }
}

/// The memory map that the processor uses now.
pub(super) struct Maps {
    protection: Protection,
    kernel: Page,
    active: Page,
    /// The program that ran before.
    last: Option<ProgramId>,
}

impl Maps {
    pub(super) const fn new(protection: Protection, kernel: Page) -> Self {
        Self {
            protection,
            kernel,
            active: kernel,
            last: None,
        }
    }

    /// Prepares the processor for a program.
    pub(super) fn enter(&mut self, run: &Run) {
        if self.active != run.map || run.new_map {
            let mut value = run.map.address();
            if self.protection.has(CACHE_NUMBERS) {
                value |= run.cache_number;
                if !run.new_map {
                    value |= KEEP_CACHE;
                }
            }
            // SAFETY: The upper half of each map is the one of the kernel.
            unsafe { use_map(value) }
            self.active = run.map;
        }
        if self.last != Some(run.program) {
            self.last = Some(run.program);
            clear_data_segments();
            if self.protection.forget_branches {
                // SAFETY: The processor has the register and permits the value.
                unsafe { write_register(PREDICTION, FORGET) }
            }
        }
    }

    /// Stops the use of a map before its pages are free.
    pub(super) fn leave(&mut self, top: Page) {
        if self.active == top {
            // SAFETY: This is the map from the start of the kernel.
            unsafe { use_map(self.kernel.address()) }
            self.active = self.kernel;
        }
    }
}
