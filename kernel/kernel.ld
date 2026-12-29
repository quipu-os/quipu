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

    code_start = .;
    .text : { *(.text .text.*) } :code
    . = ALIGN(4096);
    code_end = .;

    constants_start = .;
    .rodata : { *(.rodata .rodata.*) } :constants
    .got : { *(.got .got.*) } :constants
    /* Constants that contain addresses. */
    .data.rel.ro : { *(.data.rel.ro .data.rel.ro.*) } :constants
    . = ALIGN(4096);
    constants_end = .;

    data_start = .;
    .data : {
        KEEP(*(.requests_start))
        KEEP(*(.requests))
        KEEP(*(.requests_end))
        *(.data .data.*)
    } :data
    .bss : { *(.bss .bss.*) *(COMMON) } :data
    . = ALIGN(4096);
    data_end = .;

    /* No page is behind a guard. Thus a stack that becomes too long stops the
       kernel, and does not write over other data. */
    .stacks (NOLOAD) : ALIGN(4096) {
        . += 4096; /* Guard */
        stack_start = .;
        . += 64K;
        stack_end = .;
        . += 4096; /* Guard */
        error_stack_start = .;
        . += 16K;
        error_stack_end = .;
    } :data

    /DISCARD/ : { *(.comment) *(.note .note.*) *(.eh_frame .eh_frame.*) }
}
