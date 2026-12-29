/* SPDX-License-Identifier: GPL-3.0-or-later */

/* Each part of the kernel starts on its own page, because the permissions are
   set for full pages. */

ENTRY(kernel_start)

PHDRS {
    code PT_LOAD FLAGS(5);
    constants PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
}

SECTIONS {
    . = 0xffffffff80000000;

    .text : { *(.text .text.*) } :code

    . = ALIGN(4096);
    .rodata : { *(.rodata .rodata.*) } :constants
    .got : { *(.got .got.*) } :constants

    . = ALIGN(4096);
    .data : {
        KEEP(*(.requests_start))
        KEEP(*(.requests))
        KEEP(*(.requests_end))
        *(.data .data.*)
    } :data
    .bss : { *(.bss .bss.*) *(COMMON) } :data

    /DISCARD/ : { *(.comment) *(.note .note.*) *(.eh_frame .eh_frame.*) }
}
