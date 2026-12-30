# Specification: milestone 1

This document says what Quipu OS 0.1.0 does, and how its parts work together. It
uses the words of the [glossary](../../GLOSSARY.md). When the code and this
document do not agree, one of them has an error: correct it in the same pull
request.

| Part | What it contains |
| ---- | ---------------- |
| [Problem statement](#problem-statement) and [solution](#solution) | Why this milestone exists |
| [User stories](#user-stories) | What a user can do |
| [Parts of the system](#parts-of-the-system) | The programs and libraries, and who sends messages to whom |
| [Kernel](#kernel) | Access, messages and the list of kernel calls |
| [Programs](#programs) | Program cards, access to files, and the interface for programs |
| [Store](#store) | Objects, versions, runs, and the rules for a change |
| [Disk format](#disk-format) | Each byte on the disk |
| [Undo and redo](#undo-and-redo) | The rules, with examples |
| [Shell commands](#shell-commands) | What you type, and what you see |
| [Targets](#targets) | The three numbers, and how to measure them |
| [Testing decisions](#testing-decisions) | Where the tests connect, and what they do not show |

## Problem statement

You start a program, and it changes your files. Then you see that the result is
wrong. On most systems you now have three problems:

- You do not know exactly what the program changed.
- You can go back to an old copy of all files, but then you lose your own later
  work.
- The program could read and change all your files, also those that you did not
  give to it.

## Solution

Quipu records which program made each change. You undo the changes of one
program, and your later work stays. Quipu asks only about the places that the
program and you both changed. A program gets only the files that you name in the
command.

Milestone 1 is a text shell in a virtual machine (QEMU, 64-bit x86). It shows
this idea from start to end: two programs change files, and you undo the changes
of only one.

## User stories

### Start and stop

1. As a user, I want Quipu to start with one command on my computer, so that I
   can try it without an installation.
2. As a user, I want to see the prompt in less than 2 seconds, so that I do not
   wait for the system.
3. As a user, I want a new store on an empty disk without a question, so that
   the first start is simple.
4. As a user, I want my files to be there after a restart, so that I can trust
   the system.
5. As a user, I want to close the window of the virtual machine at any time and
   keep each change that was saved, so that a power failure does not destroy my
   work.
6. As a user, I want Quipu to start also when the store is damaged, and to write
   nothing more when it finds the damage, so that the damage does not become
   larger.

### Files and settings

7. As a user, I want to list the files in a folder, so that I know what I have.
8. As a user, I want to show a text file, so that I can read it.
9. As a user, I want to edit a text file on the full screen, so that I can write
   my own text.
10. As a user, I want `edit` to save when I stop typing, so that I cannot forget
    to save.
11. As a user, I want to make a new file with `edit`, so that I need no extra
    command.
12. As a user, I want to change the name of a file and move it to a different
    folder, so that I can keep my files in order.
13. As a user, I want to remove a file or a folder, so that I see only what I
    need.
14. As a user, I want to make a folder, so that I can put files together.
15. As a user, I want to see and change a setting, so that programs work as I
    like.
16. As a user, I want to see each typed letter immediately, so that the system
    feels fast.
17. As a user, I want to stop a program with Ctrl+C, also when it is in an
    endless loop, so that I always have control.

### Access

18. As a user, I want a program to get only the files that I name in the
    command, so that it cannot read my other files.
19. As a user, I want a program to get only read access when it does not need
    more, so that it cannot damage a file by mistake.
20. As a user, I want to see the access of a command before I start it, so that
    I can decide.
21. As a user, I want one question before I give a program my full home folder,
    so that a typing error does not show all my files.
22. As a user, I want the access to end when the program stops, so that programs
    do not collect access.
23. As a user, I want a program with an error to stop alone, so that my other
    work continues.

### History

24. As a user, I want to see all changes with the program that made them, so
    that I know what occurred.
25. As a user, I want to see the history of one file, also after a new name or
    after I removed it, so that I can find who changed it.
26. As a user, I want to see one step for one start of a program, so that the
    history is short.
27. As a user, I want to see which runs are undone, so that I know the state of
    my files.

### Undo

28. As a user, I want to undo the last run of a program by its name, so that I
    do not search for a number.
29. As a user, I want to undo one exact run by its number, so that I can take
    back an older change.
30. As a user, I want my later work in the same file to stay, so that undo is
    safe.
31. As a user, I want a question only about the lines that the program and I
    both changed, so that I make few decisions.
32. As a user, I want to write my own text as the answer to a question, so that
    I can use a part of each side.
33. As a user, I want to stop at a question and have no change at all, so that I
    can think first.
34. As a user, I want to go back more than one step with `undo`, `undo`, `undo`,
    as in an editor.
35. As a user, I want to take back an undo with `redo`, also after new work, so
    that an undo is never a risk.
36. As a user, I want to see what the undo did to each file, so that I can check
    it.
37. As a user, I want to see the files that a different program made from the
    undone data, so that I can decide about them.
38. As a user, I want a question before the text of an undone program comes
    back, so that an old error does not return without a message.
39. As a user, I want undo to work for settings, names, folders and files that
    are not text, so that one command is sufficient for all of them.
40. As a user, I want an undo of 1,000 files in less than 1 second, so that a
    large mistake is also easy to correct.

### Developers

41. As a developer of a program, I want a small library with files, settings and
    the screen, so that I can write a program without knowledge of the kernel.
42. As a developer of a program, I want to write in one short text which access
    my program needs, so that the user sees it.
43. As a developer of a program, I want an error when a file changed after I
    read it, so that my program never removes the work of a different one.
44. As a developer of Quipu, I want to test the store and undo on Linux, so that
    millions of random tests are possible.
45. As a developer of Quipu, I want to test the full system in QEMU with one
    command, so that each change is checked in the same way.

## Implementation decisions

### Parts of the system

| Part | Task | License |
| ---- | ---- | ------- |
| Kernel | Memory, threads, messages, access, interrupts, the timer | GPL-3.0-or-later |
| Launcher | The first program. It starts all others and gives them their access. | GPL-3.0-or-later |
| Disk driver | Reads and writes blocks of the virtio disk | GPL-3.0-or-later |
| Keyboard driver | Reads the keys of the virtio keyboard | GPL-3.0-or-later |
| Terminal | Shows text on the screen, and gives keys to one program at a time. In this milestone it is also the driver of the screen. | GPL-3.0-or-later |
| Store service | Connects the store library to messages and to the disk driver | GPL-3.0-or-later |
| Store library | Objects, versions, the record, the disk format, undo and redo. It also builds on Linux. | GPL-3.0-or-later |
| Shell | Reads commands, shows results, asks the questions of undo | GPL-3.0-or-later |
| Programs | `show`, `edit`, `format`, `replace`, `report` | GPL-3.0-or-later |
| Message definitions | The numbers and types of all kernel calls and messages | MIT OR Apache-2.0 |
| Program library | The interface for programs | MIT OR Apache-2.0 |

- The message definitions are the only place that defines a kernel call or a
  message. The kernel, each service and the program library use this same crate,
  and they are built together. Thus there is no second definition that can be
  different.
- The store library does not know messages or devices. It uses a disk through a
  small interface: number of blocks, read blocks, write blocks, flush. On Linux,
  a test gives it a simulated disk.
- The kernel, the launcher, the store and the shell can break the rules of
  access. The drivers too, because a device can read and write all memory until
  Quipu uses an IOMMU. These parts stay small.

A service can send messages only to a service below it in this list. Thus two
services never wait for each other:

1. shell
2. launcher
3. programs that the launcher started
4. store
5. keyboard driver
6. disk driver, terminal

The terminal tells the launcher about Ctrl+C with a notice, which does not wait.

### Start of the system

1. The firmware (UEFI or BIOS) starts Limine 12.12.0. It shows no menu.
2. Limine loads the kernel and the programs of the start image into memory. The
   programs are not in the store. Thus Quipu starts also when the store is
   damaged.
3. The kernel makes its own memory map and starts only the launcher.
4. The launcher starts the drivers, the terminal, the store and the shell.
5. The store opens the last complete save, and the shell shows its prompt.

Decisions about the start:

- The start image works with UEFI and with BIOS, and the tests start both.
- The build downloads `limine-binary.tar.xz` of release 12.12.0 and stops when
  its SHA-256 is not
  `112c67884dcd7c9d3c2305fa039776915ac1bd7d3eb971cb3e744ebb9218ad30`.
- We write the interface to Limine ourselves, because the ready library needs
  nightly Rust.
- One command, `cargo xtask run`, builds the start image and starts QEMU. It
  makes a virtual disk of 1 GiB when there is none, and it never changes a disk
  that exists.
- The virtual machine is `q35` with one processor core, 256 MiB of memory, a
  virtio disk, a virtio keyboard, a standard screen and a serial port. The disk
  must not use a mode of QEMU that ignores a flush.
- When a service stops because of an error, the launcher shows this on the
  screen, and Quipu needs a restart. An automatic restart of a service comes
  later.

### Kernel

The kernel has memory, threads, messages, access, interrupts and the timer, and
nothing else. It uses one processor core, and each program has one thread.

#### Memory

- Each program has its own memory map. It cannot see the memory of the kernel or
  of a different program.
- No page permits write and run at the same time. This is also correct for the
  kernel.
- The launcher sets a memory limit for each program. The first limit is 64 MiB.
  The memory of the kernel for this program, for example its page tables, counts
  too.
- When a program stops, the kernel gets all its memory back. A page that two
  programs share is free when the last one releases it.
- The program that makes a page pays for it until the page is free, or until this
  program stops. Thus a program cannot get more memory than its limit when it
  gives memory to a different program. When the maker stops before the other
  program releases the page, nobody pays for it any more. The launcher decides
  which programs start, so one program alone cannot use this to get past its
  limit.
- The memory of the files in the start image and of the screen never becomes free
  memory, because the kernel uses it too.
- Memory in one piece for a device never becomes free memory either. The device
  can still write to it after its driver stopped, and nothing stops the device
  before the next start of the machine. Thus a driver gets this memory one time
  and keeps it.
- The rule for write and run is also correct for a page that two programs share:
  one of them cannot write to it while the other one runs it.
- New memory always contains zeros.
- Programs cannot use the registers for fast calculations (SSE and AVX), because
  the kernel would have to save them at each change of the program.

#### Time and priority

- The timer interrupts a program that runs too long. Thus an endless loop cannot
  stop the others.
- There are two levels: services and programs. A service that is ready always
  runs before a program. In one level, each one gets 5 ms, and then the next one
  runs.
- The time that the kernel works for a call of a program is a part of the 5 ms of
  this program. Thus a program with long calls gets no more time than the others.
  Nothing interrupts a call. For most programs, the longest one fills 16 MiB with
  zeros and needs some milliseconds. A service with the log right can write 1,024
  bytes to the log, which needs up to 0.3 s on a real serial port.
- A program that waits keeps the rest of its 5 ms. When it is ready again, it is
  the next one in its level. Thus a program with many short messages does not
  wait each time for the full 5 ms of an endless loop, but it also gets not more
  time than the loop.
- The kernel gives the time since the start in nanoseconds. It reads the clock
  of the machine one time at the start, as UTC.

#### Protection of the processor

- The kernel uses PCID when the processor has it. It keeps the address cache of
  each program, which makes a message faster.
- The kernel uses IBPB, when the processor has it, at each change from one
  program to a different one. It removes what the processor learned from the
  program before. A message with its answer then needs about 1.2 µs, which is
  fast enough.

- The kernel uses SMEP and SMAP when the processor has them. Then a mistake in
  the kernel cannot run the code of a program, or use its memory at the address
  of the program. With UMIP, a program cannot read the addresses of the tables of
  the kernel.

#### Access in the kernel

Each program has a table with 256 places. A program names an access only by its
index in this table. Index 0 is always empty. A program cannot make an access
from a number.

| Kind | What it permits |
| ---- | --------------- |
| Port | Receive messages |
| Connection | Send messages to one port. It has a mark, a number of 64 bits. |
| Answer | Answer one message, one time |
| Memory | Use some pages: read, write or run |
| Program | Start and stop one program |
| Start right | Make new programs. Only the launcher has it. |
| Device right | Get interrupts, the registers of a device, and memory for a device. Only the launcher and the two drivers have it. |
| Log right | Write to the serial port. Only the launcher and the services have it. |

- An access that a program gives away leaves its table. To keep it, the program
  first makes a copy. When the call gives an error, the program still has it.
- A port, an answer and a program have only one owner, so a copy of them is not
  possible.
- A copy of an access to memory can have fewer rights, but never more.
- When nobody has the access to a program any more, a program that runs
  continues, and one that did not start goes away.

At the start, the kernel gives the launcher these three rights, the memory with
each file of the start image, and the screen memory. The launcher also gets one
page with the names of the files, the form of the screen and the command line of
the kernel. It gives each service only what it needs.

The owner of a port sets the mark when it makes a connection. The kernel puts
the mark on each message from this connection. The sender cannot see or change
it, also when it gives the connection to a different program.

#### Messages

- A message has four numbers of 8 bytes, and it can give one access. The answer
  has the same form.
- The sender waits until it gets the answer. When the receiver is busy, the
  sender waits in a queue, and the first one in the queue is the first one to
  continue.
- When the receiver stops, the sender gets the error `OTHER_STOPPED`.
- Large data is in shared memory: the sender gives an access to memory. The
  receiver copies the data into its own memory before it checks or uses it,
  because the sender could change it at the same time.
- A notice is a message without an answer: one number and the mark. The kernel
  sends notices for interrupts, timers and stopped programs. Notices with the
  same mark that wait at a port become one notice, and their numbers are joined
  with OR. Thus a sender cannot fill the memory of the kernel.
- A port gives the notices that wait before the messages that wait.
- A message or an answer that gives an access needs a free place in the table of
  the receiver. Thus `send` needs one free place, and `receive` needs two: one
  for the access, and one to answer. Without them, the call gives `TABLE_FULL`
  and does nothing.
- When the sender stopped before the answer, the answer goes away. This is not an
  error.

The registers of a kernel call (instruction `syscall`):

| Register | In | Out |
| -------- | -- | --- |
| `rax` | Number of the call | Error, or 0 |
| `rdi` | Access that the call uses | `receive`: the mark |
| `rsi`, `rdx`, `r8`, `r9` | Four numbers | Four numbers |
| `r10` | Access to give, or 0 | Index of the received access, or 0 |
| `r12` | `receive`: access of kind answer, or 0 | `receive`: the new answer access, or 0 for a notice |
| `rcx`, `r11` | | The processor changes them |

All other registers keep their value. An output that a call does not use is 0.
When a call gives an error, only `rax` changes.

#### List of kernel calls

| No. | Call | What it does |
| --- | ---- | ------------ |
| 1 | `send` | Sends a message and waits for the answer |
| 2 | `receive` | Answers a message, if there is one to answer, and waits for the next message |
| 3 | `notify` | Sends a notice and does not wait |
| 4 | `stop` | Stops this program with a result number |
| 5 | `port_new` | Makes a port |
| 6 | `connection_new` | Makes a connection to a port, with a mark |
| 7 | `access_copy` | Makes a copy of an access, with the same rights or fewer |
| 8 | `access_drop` | Releases an access |
| 9 | `memory_new` | Gets new pages. With the device right, the pages are in one piece, and the call gives their physical address. |
| 10 | `memory_device` | With the device right: gives access to the registers of a device, or to the list of devices (PCI) |
| 11 | `memory_map` | Puts pages at an address: read, read and write, or read and run |
| 12 | `memory_unmap` | Removes pages from an address |
| 13 | `program_new` | Makes a program from a program file (ELF) in memory, with a memory limit. The call gives a port and a mark for the notice that this program stopped. |
| 14 | `program_give` | Puts an access into the table of a program that did not start yet |
| 15 | `program_start` | Starts the program |
| 16 | `program_stop` | Stops the program |
| 17 | `interrupt_new` | Connects an interrupt of a device to a port, with a mark for its notices |
| 18 | `time` | Gives the time since the start, and the UTC time of the start |
| 19 | `timer` | Sends a notice with a given mark to a port at a given time |
| 20 | `log` | Writes text to the serial port |

| No. | Error | Meaning |
| --- | ----- | ------- |
| 1 | `NO_ACCESS` | The index is empty, or the access does not permit this |
| 2 | `OTHER_STOPPED` | The receiver stopped before it answered |
| 3 | `UNKNOWN_CALL` | There is no call with this number |
| 4 | `BAD_ARGUMENT` | A number or an address is not correct |
| 5 | `NO_MEMORY` | The memory limit of the program is reached, or the memory is full |
| 6 | `TABLE_FULL` | The table of the program has no free place |

When a program does something that is not permitted, for example it reads the
memory of the kernel, the kernel stops only this program. The launcher gets the
reason, and the shell shows it.

The kernel has fixed limits, so that no program can fill its memory. At a limit,
a call gives `NO_MEMORY`.

| What | Limit |
| ---- | ----- |
| Programs at the same time | 32 |
| Ports that one program made | 32 |
| Marks that one program made | 128 |
| Pieces of memory that one program made | 128 |
| Size of one piece of memory, and of one call for it | 16 MiB |
| Addresses with memory in one program | 256 MiB |
| Timers | One for each port and mark. A second call replaces the first one. |
| Interrupts of devices | 32 |
| Parts of a program file that go into the memory | 8 of at most 32 entries |
| Stack of a program | 128 KiB. A stack that becomes longer stops the program. |

For the size of a piece, for the parts of a program file, and for a text of more
than 1,024 bytes in `log`, the error is `BAD_ARGUMENT`.

#### Messages between the services

In each message, the first number is the number of the message. In each answer,
the first number is an error, or 0.

| Receiver | From | Messages |
| -------- | ---- | -------- |
| Launcher | Shell | List the programs with their cards. Start a program with its words and its access, and answer when it stops. |
| Launcher | Terminal | Notice: Ctrl+C |
| Store | Launcher | New run with its list of access, and the connection for it. End of a run. |
| Store | Shell | Find a name. List a folder. List settings. New run for a command of the shell. Save a change. History. Start an undo or a redo, answer a question, finish it, or stop it. |
| Store | Programs | See [Interface for programs](#interface-for-programs) |
| Terminal | Launcher | New connection for a program, which then gets the keys. End of this connection: the shell gets the keys again. |
| Terminal | Shell, programs | Show text, wait for a key with a time limit, screen size, full screen on or off, place of the cursor, clear |
| Terminal | Keyboard driver | A key goes down or up |
| Disk driver | Store | Number of blocks, read, write, flush |

The messages to the disk driver:

| No. | Message | Numbers | Memory | Answer |
| --- | ------- | ------- | ------ | ------ |
| 1 | Number of blocks | | | The number of blocks of 4,096 bytes |
| 2 | Read | First block, number of blocks | To read and write | The data is in the memory |
| 3 | Write | First block, number of blocks | To read | The disk has the data, but it is not safe yet |
| 4 | Flush | | | All writes that have an answer are safe |

| No. | Error | Meaning |
| --- | ----- | ------- |
| 1 | Unknown message | There is no message with this number |
| 2 | Bad blocks | A block is not on the disk, or the number of blocks is 0 or more than 256 |
| 3 | Bad memory | The message gives no memory, or the memory is too small or does not permit this |
| 4 | Disk error | The disk could not do this. After a write or a flush, nobody knows which data is on the disk. |

- The answer gives the memory back, also with an error. Thus the store uses one
  piece of memory for all its messages.
- The driver does one message at a time. It copies the data between the memory
  of the message and its own memory for the device.
- A disk that cannot do a flush is an error at the start, because the store
  could never know that its data is safe.
- When the device breaks the rules of virtio, the driver stops. The store then
  gets the error `OTHER_STOPPED`, and the launcher shows that the driver
  stopped.

- In a message with contents, one number has a place for "which part changed".
  In this milestone it is always 0, which means "not known". Later, a program
  can use it for a small change in a very large file.
- The terminal uses the US keyboard layout. It shows text only: a control
  character other than a new line or a tab becomes a visible sign. Thus the text
  in a file cannot change the screen in a surprising way.

### Programs

#### Program card

Each program file has a section `.quipu.card` with a short text in UTF-8. The
shell reads it to know which access the program needs. Example:

```text
name: replace
about: Replaces a text in one or more files.
arg: text OLD
arg: text NEW
arg: files FILE change
```

| Line | Meaning |
| ---- | ------- |
| `name:` | The name of the program: small letters and digits, and the first one is a letter |
| `about:` | One sentence for `help` |
| `arg: text NAME` | A word that is not a file |
| `arg: file NAME read` or `change` | One file that exists |
| `arg: files NAME read` or `change` | One or more files or folders. Only the last argument can have this kind. |
| `arg: new NAME` | The name of a file that does not exist. The program can make this one file. |
| `arg: file-or-new NAME` | One file to change, or one new file |
| `arg: setting NAME read` or `change` | One setting, also of a different program |
| `hand: yes` | The user works by hand in this program. The history shows "you". |

An unknown line, or a line in a wrong form, is an error, and the program does
not start.

#### How a program gets its access

1. You type `format notes.txt`.
2. The shell reads the card of `format`. It finds the object of `notes.txt` in
   the store. The search starts in the home folder.
3. The shell tells the launcher the program, the words of the command, and the
   list of access: object and right.
4. The launcher asks the store for a new run with this list. The store gives a
   connection, and its mark is the number of the run.
5. The program starts with two connections: to the store and to the terminal.
6. The program names a file by its place in the list: file 1, file 2. It cannot
   name a different object.
7. The program stops. The launcher tells the store the end of the run, and the
   store refuses each later message with this mark.

A change belongs to the run in the mark, also when the program gave its
connection to a different program.

| You type | The program gets |
| -------- | ---------------- |
| `show notes.txt` | `notes.txt`, only to read |
| `format notes.txt` | `notes.txt`, to read and change |
| `format *.txt` | The files that match at this moment |
| `format projects/` | The folder `projects`, and all that is in it, also what comes later in this run |
| `report notes.txt new.txt` | `notes.txt` to read, and one new file with the name `new.txt` |
| `format` | Nothing. The shell says what the command needs. |

Each program can also read and change its own settings, and these changes are in
the record. A program gets a setting of a different program only when you name
this setting in the command. A private folder for each program comes with the
first program that needs one.

A program cannot ask for one more file while it runs.

#### Interface for programs

The program library gives these functions. The messages for them are in the
message definitions.

| Function | What it does |
| -------- | ------------ |
| Words | The words of the command |
| Files | The files that the program got: number, name as you typed it, kind, rights |
| Items of a folder | The files and folders in a folder that the program got. Each one gets a number too. |
| Open | Gives the current version of a file: its version number and its size. The store records that this run read this version. |
| Read | Copies a part of an open version into the memory of the program |
| Setting | Gives the value of an own setting, or "no value" |
| Save | Saves one change, see below |
| Show text, wait for a key, full screen, cursor | The terminal |
| Time | The time of now |
| Stop | Ends the program with a result number. 0 is good. |

One change is a list of items, and the store saves all of them or nothing. An
item is one of these:

- new contents for a file or a setting
- a new file, folder or setting
- a new name or a new folder for an object
- the removal of an object

Each item for an object that exists has the version that the program started
from. One change has only one item for each object. The store checks all items
together, so one change can give two files each other's name.

| Error of save | Meaning |
| ------------- | ------- |
| No access | The run cannot change this object |
| Changed later | A different run changed the object after the version in the item. The program must read it again. |
| Same object | Two items of the change have the same object |
| Name is taken | An object in this folder has this name |
| Bad name | See [Names and limits](#names-and-limits) |
| No object | The object does not exist, or it is removed |
| No folder | The folder does not exist, or it is not a folder |
| Folder is not empty | Only an empty folder can be removed |
| Folder in itself | A folder cannot go into a folder that is in it |
| Not text | The value of a setting is not a text |
| Wrong kind | A folder has no contents, and a setting has a fixed name |
| No items | A change has one item or more |
| Too large | The file or the change is larger than the limit |
| Disk is full | There is no free block |
| Read only | The store is damaged, or the disk had an error |

#### Programs of this milestone

| Program | What it does |
| ------- | ------------ |
| `show FILE` | Shows a text file. For a file that is not text, it shows only the size. |
| `edit FILE` | Changes a text file on the full screen, or makes a new one |
| `format FILE...` | Removes spaces at the end of lines, changes `* ` at the start of a line to `- `, and makes a heading of the first line: `# ` and a large first letter. When a line is longer than the setting `format/width` (80 when it has no value), it increases this setting to the next multiple of 20. |
| `replace OLD NEW FILE...` | Replaces each `OLD` with `NEW` |
| `report FILE NEW` | Makes a new file with the number of lines and words of a file, and its headings |

- `format` and `replace` save one change for each file, and only when the
  contents are different.
- `format/width` has no other effect in this milestone. It shows that undo also
  works for settings.
- `edit`: the arrow keys, Home, End, Page Up and Page Down move the cursor.
  Ctrl+Q saves and closes. It saves 2 seconds after you stop typing. When you do
  not stop, it saves 30 seconds after the first letter that is not saved. There
  is no "close without saving", because `undo` takes back the full edit. One
  start of `edit` is one run, so all its versions are one step in the history.

### Store

#### Objects, versions and runs

| Item | What it contains |
| ---- | ---------------- |
| Object | One file, folder or setting. Its number never changes and is never used again. |
| Version | Name, folder and full contents of an object at one time, or "removed" |
| Change | One save: the run, the time, and for each object the old and the new version |
| Run | One start of a program, or one command of the shell that changes something |
| Read | A run opened a version. There is one item for each version, not for each small read. |

- The name is a part of the version. Thus a file keeps its history when it gets
  a new name.
- A removed object keeps its history. "Removed" is a version too. It has the
  last name and folder of the object, and no contents.
- When a program makes a setting that was removed before, it is the same object.
  Thus one key always has one history. A new file with the name of a removed
  file is a new object.
- Runs, changes and objects have numbers that only increase. They start at 1. In
  one object, the first version has the number 1.
- The run keeps: program, length and checksum of the program file, command, who
  started it, start time, stop time and result. When the power stops during a
  run, it has no stop time.

#### Rules for a change

- **All or nothing.** After a power failure, the store has all items of a change
  or none.
- **No lost update.** The store refuses an item when its version is not the
  current one. This rule is also applicable to undo.
- **Safe before the answer.** The store answers a save only after the disk
  completed the flush.
- **Reads come before the change.** The reads of a run go to the disk with its
  next save, or with the end of the run. Thus the record never has a change
  without the reads before it. A save of a different run can write them earlier.

#### Names and limits

| Subject | Limit |
| ------- | ----- |
| Name | 1 to 255 bytes in UTF-8, without `/`, `*`, `"` and control characters. `.` and `..` are not names. Large and small letters are different. |
| Setting | Its key is `program/name`, up to 255 bytes. Its value is UTF-8 without a zero byte, up to 1,024 bytes. |
| Name of a program | Small letters `a` to `z` and digits. The first one is a letter. |
| File | 16 MiB |
| One change of a program | 1,024 items and 16 MiB of contents. The undo of a run does not have this limit. |
| Command | 1,000 bytes |
| Disk | 4 MiB to 320 GiB |

A text file is valid UTF-8 without a zero byte, and not larger than 1 MiB. All
other files are one piece for undo.

#### A damaged store

- Each read from the disk checks the checksum of the block. A full check of the
  disk does not occur at the start.
- When the contents of one file are damaged, only this file gives an error. The
  file can still get new contents.
- A block that the disk cannot read is a damaged block.
- When the store finds a damaged block in the record, it shows an error and
  writes nothing more until the next start. Files that it can still read are
  available. The next start finds the damage again when it reads the same block.
  A save cannot make the damage larger, because it never writes over a block
  that is in use, and it must read each part of the record that it changes.
- When the disk cannot read both copies of the header at one place, the newest
  save can be there. The store then opens the save at the other place, and writes
  nothing until the next start.
- When no header is correct, the store is not available. The shell starts, shows
  the error, and `help` works.
- After an error of a write or a flush, the store writes nothing more until the
  next start, because it does not know which data arrived.
- The store makes a new store only when the first 258 blocks of the disk contain
  only zeros. Thus it never writes over other data. A part of the header of the
  new store is also permitted there, because the power can fail while the store
  is new. When this failure leaves random data in the header, the store refuses
  the disk. The disk then has no user data, and the user can make a new one.
- When the disk has a newer format, the store does not open it.
- When the store does not write, or when the disk is full, `show` and `history`
  continue to work. The read by `show` is then not in the record. This is safe,
  because `show` makes nothing from the data.

### Disk format

This is format 1. All numbers have the low byte first, except the numbers in the
keys of the tree: they have the high byte first, so that they sort correctly. A
block has 4,096 bytes. A checksum is CRC-32C.

The format is a part of the public interface. Before version 1.0, a new minor
version of Quipu can have a format that does not open old disks. The list of
changes then says this.

#### Save

1. Write all new blocks to free places. A block that the last save uses never
   changes.
2. Flush.
3. Write the header.
4. Flush.

When the power stops before the header is complete, the last header is still
correct, and the store opens the last save. Nothing needs a repair.

At the start, the store does a flush after it reads the headers. The store can
start again without a power failure, and then the last save can still be in the
memory of the disk. The next save writes over blocks that only earlier saves use,
so the last save must be safe first. When this flush gives an error, the store
writes nothing until the next start.

#### Header

There are two places for a header, and each place has two copies: blocks 0 and
1, and blocks 256 and 257. A save with an even number uses the first place, and
a save with an odd number uses the second one. The store opens the correct
header with the highest save number.

| Byte | Size | Contents |
| ---- | ---- | -------- |
| 0 | 8 | `QUIPUFMT` |
| 8 | 4 | Format number: 1 |
| 12 | 4 | Parts of the format that a program must know. If a bit is set that it does not know, it must not open the disk. |
| 16 | 4 | Parts that a program can ignore safely, also when it writes |
| 20 | 4 | Size of a block: 4,096 |
| 24 | 8 | Number of blocks on the disk |
| 32 | 8 | Number of this save |
| 40 | 12 | Pointer to the root of the tree |
| 52 | 4 | 0 |
| 56 | 8 | Next object number |
| 64 | 8 | Next run number |
| 72 | 8 | Next change number |
| 80 | 8 | Free blocks |
| 88 | 8 | Blocks with contents of current versions |
| 96 | 8 | Blocks with the tree and the counters |
| 104 | 8 | Block where the next search for free blocks starts |
| 112 | 4 | Bytes that a node of the tree can use: 4,096 |
| 116 | 4 | Pointers in a pointer block: 341 |
| 120 | 4 | Pointers in a version: 32 |
| 124 | 4 | Counters in a counter block: 1,024 |
| 128 | 4 | Pointers in an index block of the counters: 256 |
| 132 | 4 | Largest contents in the version itself: 1,024 |
| 136 | 4 | Reserve for removals, in blocks: 1% of the disk, and 64 or more |
| 140 | 4 | Limit for old versions, in percent of the disk: 25 |
| 144 | 4 | 1 when "Delete forever" must still write zeros, or 0 |
| 148 | 4 | Number of pointers that follow |
| 152 | 12 each | Pointers to the index blocks of the counters |
| 4,092 | 4 | Checksum of the bytes 0 to 4,091 |

The sizes are in the header, so that a test can use small sizes and get a deep
tree with few files.

#### Pointer

A pointer has 12 bytes: the number of a block (8) and the checksum of this block
(4). Block 0 means "no block". Each read compares the checksum.

#### Block counters

Each block has a counter of 4 bytes: how many pointers go to it. 0 is a free
block. The header blocks have the counter 1. The counters are in counter blocks,
the pointers to these are in index blocks, and the pointers to the index blocks
are in the header. A changed counter block goes to a new place, like all other
blocks.

An index block has 16 bytes for each counter block: the pointer (12), and how
many blocks in this part of the disk are free (4). When the pointer is empty,
all counters of this part are 0.

A block that becomes free in a save can be used only after this save is
complete.

#### Tree

One sorted tree has all records. A changed node goes to a new block, and also
each node above it.

| Byte of a node | Size | Contents |
| -------------- | ---- | -------- |
| 0 | 2 | `0x5154` |
| 2 | 1 | 0 for a node with records, 1 for a node with pointers |
| 3 | 1 | 0 |
| 4 | 2 | Number of items |
| 6 | 2 | Used bytes |
| 8 | 8 | 0 |
| 16 | | Items: size of the key (2), size of the value (2), key, value |

The value of an item in a node with pointers is a pointer, and its key is the
first key of the node that the pointer goes to. A key with its value has 1,356
bytes or less, so three items always fit in a node. Only the root can be empty.

| Key | Value | Use |
| --- | ----- | --- |
| `N`, folder (8), name | Object (8) | Find a name |
| `O`, object (8), 1, version (4) | Version, see below | All versions of an object are next to each other |
| `O`, object (8), 2, version (4), run (8) | Time (8) | Who read this version |
| `C`, run (8), change (8), item (4) | Object (8), old version (4), new version (4), answers (1) | All changes of a run are next to each other |
| `A`, run (8), change (8), item (4), part (4) | Up to 128 times: first line (4), number of lines (4) | Lines that have this undo as their author |
| `T`, change (8) | Run (8), time (8), number of items (4) | Find a change |
| `R`, run (8) | Run, see below | Find a run |
| `D`, run (8), object (8), version (4) | Time (8) | What this run read |

- An old version with the number 0 means "the object did not exist".
- The first item of a change, the first part of a record `A` and the first line
  of a text have the number 0.
- A removed file or folder has no record `N`. A removed setting keeps it, so the
  store finds the object when a program makes the setting again.
- "Answers" shows which parts have this undo as their author because of an
  answer: bit 0 the name, bit 1 the full contents, bit 2 the lines in the
  records with the key `A`. See [Text of an undone run](#text-of-an-undone-run).
- Times are milliseconds since 1 January 1970, UTC.
- Three folders are always there and have fixed object numbers: the home folder
  (1), the settings (2) and a folder for later private folders of the programs
  (3). They have no version and no name. The first new object gets the number 4.

| Version | Size | Contents |
| ------- | ---- | -------- |
| Run | 8 | The run that made it |
| Change | 8 | The change that made it |
| Folder | 8 | Object number of the folder |
| Kind | 1 | 1 file, 2 folder, 3 setting. Add 128 for "removed". |
| Type of contents | 1 | 0: equal blocks are shared. Other numbers are for later methods. |
| Size of the name | 1 | |
| Name | 1 to 255 | |
| Place of the contents | 1 | 255: the contents follow here. 0 or more: the number of levels of pointer blocks. |
| Contents | 0 to 1,024 | Or: size (8) and 1 to 32 pointers |

| Run | Size | Contents |
| --- | ---- | -------- |
| Marks | 1 | Bit 0: too old to undo. Bit 1: work by hand. |
| Kind of undo | 1 | 0 no undo, 1 `undo`, 2 `undo` with a name or a number, 3 `redo` |
| Undone run | 8 | The run that this undo takes back, or 0 |
| Started by | 8 | The run that started it, or 0 for the shell |
| Start, stop | 8, 8 | Stop is 0 when it is not known |
| Result | 4 | |
| Program file | 4, 4 | Length and checksum |
| Size of the program name | 1 | |
| Program name, command | | The command goes to the end of the value |

#### Contents of a file

- Contents up to 1,024 bytes are in the version itself.
- Larger contents are in blocks of 4 KiB. The rest of the last block contains
  zeros. When there are more than 32 blocks, pointer blocks with 341 pointers go
  between.
- A new version shares each equal block with the version directly before it, also
  when the block is at a different place in the file. The store finds candidates
  with the checksum and then compares the bytes, because two different blocks can
  have the same checksum. It compares 8 candidates or fewer for each new block, so
  that a program cannot make a save slow with equal checksums.
- One version uses each block only one time, also when two parts of the file are
  equal. Thus the size of a file gives the number of its blocks.

New words in the middle of a text move all later text, so the later blocks are
not equal. In a test with a text of 20 to 73 KiB and 1,000 saves, the versions
used 29.8 MiB. By calculation, a method where the contents decide the end of
each part needs 6.8 MiB. The field "type of contents" permits such a method
later.

#### Places for later functions

The disk limit and "Delete forever" are not in this milestone, but the format
has their fields:

- The limit counts old versions and also the record.
- The removal starts with the oldest change and never removes a current version.
- A run that lost a part stays in the record with the mark "too old to undo".
  Undo then refuses before it changes anything.
- A save that is not a removal cannot use the reserve. Thus a full disk can
  still remove old versions.

### Undo and redo

Undo removes the part that one run changed, and keeps all other work. It does
not go back in time for the full system. An undo is itself a run with one
change. Thus you can undo it.

The rules R1 to R7 below come from a test with 4 million random histories.
Without them, about 1% of the histories lost later work or made a line double.

#### Which run

A run is **in effect** when no undo that is itself in effect takes it back. For
example, run 46 takes back run 41, and then run 47 takes back run 46. Now runs
41 and 47 are in effect, and run 46 is not.

| You type | Quipu takes back |
| -------- | ---------------- |
| `undo` | The newest run that is in effect and changed something. It skips the runs of `redo` and of `undo` without a name. |
| `undo format` | The newest run of `format` that is in effect and changed something |
| `undo 41` | Exactly run 41. It can also be an undo or a redo. |
| `redo` | The newest undo that is in effect, with or without a name. It skips the runs of `redo`. |

- `undo format` and `undo 41` are normal work for a later `undo`. Thus `undo`
  after `undo format` takes back that undo.
- `redo` is an undo of an undo. It uses all the rules below, so it also works
  after new work, and the new work stays.
- When the run is not in effect, Quipu says which run took it back and changes
  nothing. It also refuses a run that changed nothing, and a run that is too
  old.
- An undo always counts as a run that changed something, also when all contents
  stay equal, for example because you kept all lines of now. The reason: it
  changes which runs are in effect. Thus it is in the history, and you can take
  it back.

Example 1, more steps back and forward:

| Run | You type | Result |
| --- | -------- | ------ |
| 41 | `format notes.txt` | |
| 42 | `edit notes.txt` | |
| 43 | `undo` | Takes back 42 |
| 44 | `undo` | Takes back 41 |
| 45 | `redo` | Takes back 44. The work of `format` is there again. |
| 46 | `redo` | Takes back 43. The state is the same as after 42. |
| | `redo` | "There is nothing to redo." |

Example 2, `undo` after an undo with a name:

| Run | You type | Result |
| --- | -------- | ------ |
| 41 | `format notes.txt` | |
| 42 | `edit notes.txt` | |
| 43 | `undo format` | Takes back 41. Your edit stays. |
| 44 | `undo` | Takes back 43. The work of `format` is there again. |
| 45 | `undo` | Takes back 42 |
| 46 | `undo` | Takes back 41 |

Example 3, `redo` after new work:

| Run | You type | Result |
| --- | -------- | ------ |
| 41 | `format notes.txt` | |
| 42 | `undo` | Takes back 41 |
| 43 | `edit notes.txt`, with a new line | |
| 44 | `redo` | Takes back 42. The work of `format` is there again, and your new line stays. |
| 45 | `undo` | Takes back 43, the newest run. To take back the redo, type `undo 44`. |

#### Steps

1. The store finds all changes of the run. The changes of one run are next to
   each other in the tree.
2. It goes through them from the last to the first (R1). For each object it
   compares three versions: before the change, after the change, and now.
3. When now is equal to "after", "before" becomes the new version. The store
   does not copy the contents. There is one check before this: when a run that
   changed this object is not in effect, "before" can contain its text, and the
   shell can ask. See [Text of an undone run](#text-of-an-undone-run).
4. When now is different, the store removes the part of the run and keeps the
   rest. Text files are joined by line, settings by key, and all other files are
   one piece.
5. When the two sides changed the same place, the shell asks.
6. The store makes the names and folders of all results fit together.
7. It saves the full result as one change. When you stop at a question, or when
   an error occurs, nothing changes and no run is in the record.

#### Result for each case

| The run did this | Later, this occurred | Result of the undo |
| ---------------- | -------------------- | ------------------ |
| Changed a file | Nothing | The old version is back |
| Changed a text file | You changed other lines | The lines of the run go back, and your lines stay |
| Changed a text file | You changed the same lines | A question about these lines |
| Changed a file that is not text | You changed the file | A question: keep now, use the old version, or keep the two as separate files |
| Made a file | Nothing | The file goes away, and its history stays |
| Made a file | You changed the file | A question: keep it (recommended) or remove it |
| Changed or made a file | You removed the file | The file stays away, and undo says this (R4) |
| Removed a file | Nothing | The file is back |
| Removed a file | You made a new file with the same name | The old file comes back with a different name: `notes-old.txt`, then `notes-old-2.txt` |
| Changed the name | You changed the contents | The old name is back, and your contents stay |
| Changed the name | You changed the name too | A question: keep the name of now or use the old name (R5) |
| Changed the name | There is a new file with the old name | The file keeps its name of now, and undo says this (R5) |
| Changed a setting | You changed the same setting | A question: keep now or use the old value |
| Made a folder | There is something in it | The folder stays (R6) |
| Removed a file and its folder | Nothing | The folder comes back with the file (R6) |
| Moved a folder | The old place is now in this folder | The folder stays at its place (R6) |
| Changed a file | A different program read it and made a new file | The new file does not change. Undo shows it in a list. |

#### Rules for text

A line is the text between two line breaks. The store compares "after" with
"before" and "after" with "now", with the shortest list of differences.

- **R1.** Undo takes back each change of the run alone, from the last to the
  first. When you saved your own line between two saves of the program, this
  line stays.
- **R2.** A moved line is one part. When you keep the lines of now at one of its
  two places, the line does not go away or come back at the other place. Thus it
  is never lost and never double.
- **R3.** Undo asks only about lines that are still different from the old ones.
  When the run removed lines, and you added different lines at the same place,
  there is no conflict: both stay.
- Two changes in lines that are next to each other are not a conflict.
- **R7.** The line break at the end of a file is not a part of the last line.
  Thus a new line at the end is not a conflict with the line before it.

#### Text of an undone run

An undo can bring back text of a run that you undid before. Quipu asks before it
does this. Example:

| Run | What occurs | Line 1 |
| --- | ----------- | ------ |
| | The start | `week plan` |
| 41 | `format notes.txt` | `# Week plan` |
| 42 | `edit notes.txt` | `# Week plan for Friday` |
| 43 | `undo format`, and you keep your line | `# Week plan for Friday` |
| 44 | `undo 42` | `# Week plan` is text of run 41, which is undone. Thus a question. |

```text
notes.txt, line 1: this undo brings back text of format (run 41), which you undid.
  text of format  # Week plan
  text before it  week plan
1 text before it   2 text of format   3 edit   q stop
```

The exact rule:

- Each line has an author: the run that wrote it. A line that comes back in an
  undo keeps its first author.
- In three cases, the undo becomes the author, because you decided about this
  text: you write new text in an answer, you select the text of an undone run,
  or you keep text of the run that you undo now. Thus the same question does not
  come again.
- The question comes when undo brings back a line, and its author is not in
  effect. "In effect" is the state after this undo. Thus `redo`, and an undo of
  an undo, bring the text back without this question.
- "Text before it" is the text that this author replaced at this place. When the
  author of that text is also not in effect, the store goes one more step back.
  When there was no text, the choice is "no line".
- When the same place also has a conflict, there is only one question, with the
  choices: keep now, text of the undone run, text before it, edit.
- The rule is the same for the value of a setting, for a name, and for a file
  that is one piece. For a file that comes back and was made by an undone run,
  the choices are: leave it away, or bring it back.

The store must know for which text the undo is the author. This is in the
record, see "answers" and the key `A` in the [tree](#tree). When only the author
changes, the undo still saves a new version, and it shares all contents with the
old one.

The random tests for R1 to R7 did not include `redo`, more than one `undo` back,
and this question. The rules in [Which run](#which-run) passed 200,000 random
histories in a very simple model, where each run changes a different thing.
Their effect on the same text is not tested yet. The [testing
decisions](#testing-decisions) say how to test all three.

#### Names and folders

After all objects have a result, the store makes them fit together:

- **R5.** Two objects in one folder cannot have the same name. The object that
  already has the name keeps it.
- **R6.** A folder that is not empty stays. A folder comes back when something
  in it comes back. A folder cannot be in itself: then it stays at its place.

#### Files that depend on an undone run

After an undo, the shell shows the files that other runs made from data of the
undone run. The store finds them in the "read" records: a run that read a
version with such data passes this on to all that it saved later. Undo does not
change these files. You decide.

#### Example with a conflict

You changed the heading of `notes.txt` after `format`:

```text
> undo format
Run 41: format notes.txt tasks.txt
  tasks.txt      the old version is back
  format/width   100 -> 80
  notes.txt      1 question

notes.txt, line 1: you and format changed this line.
  now            # Week plan for Friday
  before format  week plan
1 keep now   2 use the old line   3 edit   q stop
> 1

Undo is complete. It is run 46. To take it back, type: undo
Made from data that format changed, and not changed by this undo:
  report.txt     run 43, report notes.txt report.txt
```

- Enter alone is not an answer. Thus you do not answer a question by mistake.
- With `edit`, you type the new lines, and an empty line ends the text.
- Undo shows each file that it joined or asked about. From the other files it
  shows the first 10 and the number of the rest.

### Shell commands

The prompt is `> `. A command is one line: a name and its words, with spaces
between them. A word with a space is in quotes: `edit "my notes.txt"`. All names
start from the home folder, and `/` goes into a folder: `projects/plan.txt`. `/`
alone is the home folder. `*` in the last part of a name matches any text.

The shell runs one program at a time. Ctrl+C stops it. Text that `edit` did not
save yet is then lost. Without a program, Ctrl+C clears the line, or stops an
undo at a question.

These commands are a part of the shell:

| Command | What it does |
| ------- | ------------ |
| `help` | Shows all commands and programs, with one sentence for each |
| `list [FOLDER]` | Shows the names in a folder, with size and time of the last change |
| `rename OLD NEW` | Gives a file or folder a new name, or moves it: `rename plan.txt projects/plan.txt` |
| `delete NAME...` | Removes files, or folders with all that is in them. `undo` brings them back. |
| `folder NAME` | Makes a folder |
| `set` | Shows all settings |
| `set KEY` | Shows one setting |
| `set KEY VALUE` | Changes a setting, for example `set format/width 80` |
| `history` | Shows the last 40 runs that changed something, the newest at the end |
| `history NUMBER` | Shows this number of runs. A file with a number as its name needs quotes: `history "5"`. |
| `history NAME` | Shows all changes of one file, folder or setting, also when it had a different name or is removed |
| `undo [PROGRAM or RUN]` | See [Undo and redo](#undo-and-redo) |
| `redo` | See [Undo and redo](#undo-and-redo) |
| `access COMMAND` | Shows the access that this command gives, and does not start it |

The programs are `show`, `edit`, `format`, `replace` and `report`, see
[Programs of this milestone](#programs-of-this-milestone).

- `rename`, `delete`, `folder` and `set` are runs with the mark "work by hand".
  You can undo them by name, for example `undo delete`.
- `list`, `history`, `set` without a value, `help` and `access` change nothing
  and are not in the record. `show` is a program, so its run and its read are in
  the record. `undo` skips it, because it changed nothing.
- No command replaces a file that exists. `rename` and `report` refuse a name
  that is taken.
- The shell asks one question before it gives a program the full home folder
  (`/` or `*`). The recommended answer is no.
- `list` is in the shell because a program would need access to the full home
  folder for it.
- Up and Down show earlier commands. Page Up and Page Down show earlier text, up
  to 1,000 lines.

Example of a history:

```text
> history
run  when        who     command                      changes
41   9 min ago   format  format notes.txt tasks.txt   2 files, 1 setting   undone by run 46
43   7 min ago   report  report notes.txt report.txt  1 file
45   2 min ago   you     edit notes.txt               1 file
46   now         you     undo format                  2 files, 1 setting
```

For a run that is older than one day, "when" is the date and the time in UTC.

Example of `access`:

```text
> access report notes.txt new.txt
report can read:    notes.txt
report can make:    new.txt
report can change:  its own settings
It gets nothing else.
```

### Targets

| Target | Measured from | Measured to |
| ------ | ------------- | ----------- |
| Prompt in less than 2 s | Start of the QEMU process | The shell shows its prompt |
| Typed letter in less than 16 ms | The interrupt of the keyboard in the kernel | The letter is in the screen memory |
| Undo of 1,000 file changes in less than 1 s | The interrupt of the Enter key in the kernel | The last flush of the undo is complete |

A target is met when 95% of the measurements are below the limit. The report
also always shows the middle and the slowest value, and each one that is above
the limit.

| Target | Conditions | Measurements |
| ------ | ---------- | ------------ |
| Prompt | UEFI firmware, no boot menu, no window of QEMU, a disk with a store. BIOS is measured too, but it is not the target. | 30 starts |
| Typed letter | In the shell and in `edit`, with a random time between the letters | 1,000 letters in each |
| Undo | 1,000 files of 4 KiB, all changed by one run, with no later change. The store has 400,000 versions. One half is measured directly after a restart, and the other half when the store has the data in memory. | 40 undos |

- The measurements run only on one Linux laptop (Intel Core Ultra 5 225U, NVMe
  disk) with KVM. The automatic checks on GitHub do not measure speed, because
  those machines are different each time.
- A value on the command line of the kernel turns on the time marks. The parts
  keep the marks in memory and write them to the serial port after the
  measurement. Thus the log does not change the result.
- A tool on Linux makes the disk with 400,000 versions. It uses the store
  library, so the format is the same.
- The delay of the window of QEMU is not in the numbers, because Quipu cannot
  change it.
- The limits can change after the first measurements of the full system.

What we know before the work starts, from small test programs on this laptop:

| Part | Middle | Slowest |
| ---- | ------ | ------- |
| QEMU, firmware, Limine and a small kernel, with UEFI | 633 ms | 904 ms |
| The same with BIOS | 183 ms | 273 ms |
| Message and answer in the kernel of this repository, with PCID and IBPB | 1.2 µs | not known |
| Undo of 1,000 files on Linux, 400,000 versions, read from the disk | 90 ms | 127 ms |
| The same, when you changed each file later | 314 ms | 428 ms |
| The same, with the data already in memory | 246 ms | 1,453 ms |

One undo needed 1,453 ms. It is the only one above 1 s, and we do not know the
cause. When such a value comes again in the full system, the work on the targets
must find the cause.

## Testing decisions

A good test uses a part in the same way as its user, and checks what the user
can see. It does not check private steps. Thus we can change the inner parts of
the kernel or the store, and the tests stay the same.

The tests connect at two places.

### 1. The store library, on Linux

A test calls the public interface of the store library with a simulated disk:
start a run, read, save, undo, answer, history. These tests are fast, and they
run in each automatic check.

| Test | What it checks |
| ---- | -------------- |
| Each row of [Result for each case](#result-for-each-case) | One test for each row, and one for each rule R1 to R7 |
| Each example of [Which run](#which-run) and of [Text of an undone run](#text-of-an-undone-run) | The same commands give the same results |
| Random histories, undo loses nothing | After an undo, each line of later work is there exactly as often as before, or a question was asked about it |
| Random histories, undo of an undo | The state is exactly the same as before the first undo |
| Random histories, `undo` until there is nothing to undo | The start state, without a question. This is for histories without a `redo` after new work. |
| Random histories, then `undo` some times and `redo` the same number of times | Exactly the same state |
| Random histories, `redo` after new work | The new work is there, or a question was asked about it |
| Random histories, text of an undone run | Undo never brings back text of a run that is not in effect without a question |
| Power failure | The simulated disk stops at each write. The last writes arrive fully, partly, in a different order, or with random data. The store always opens with the last complete save or the new one, and a second check counts each block again. |
| Damaged blocks | A changed byte in any block gives an error, never wrong data |
| Format | Fixed disk images from a separate small tool open correctly, and the store writes the bytes that this document gives |

- The random tests compare the store with a very simple model that keeps full
  copies of everything.
- The automatic check runs 100,000 random histories. Before a release, we run 4
  million.
- To know that the tests find errors, we put errors into the code on purpose,
  one at a time. Each one must make a test fail. The small test programs before
  this document did this with 17 errors in undo and 12 errors in the store.

### 2. The full system, in QEMU

A test starts the real start image, sends key presses to the virtual keyboard,
and reads the text that comes out. For tests, a value on the command line of the
kernel makes the terminal write all its text also to the serial port.

| Test | What it checks |
| ---- | -------------- |
| Start | The prompt appears with UEFI and with BIOS, with an empty disk and with a store |
| Commands | Each command of the shell and each program, with good and with wrong words |
| Restart | The files, the history and undo are the same after a restart |
| Stop at a random time | The test stops QEMU during a save, and starts it again. The store has the last complete save. |
| Access | A test program tries to use a file that it did not get, a wrong index, an old connection, the memory of the kernel, and the memory of a different program. Each try is refused or stops only this program. |
| Kernel | An endless loop does not stop the keyboard, and Ctrl+C ends it. A program that asks for too much memory gets an error. 10,000 starts of a program do not use up the memory. |
| Damaged store | Quipu starts, shows the error, and the disk image does not change |
| Screen | A picture of the screen is equal to the expected one |
| Undo in the shell | The full example with a conflict, with each answer |

- The tests use a start image with some more programs. They make many files,
  make a file that is not text, and try to break the rules of access. These
  programs are not in the normal start image.
- The automatic checks on GitHub use KVM when it is available. Without it, QEMU
  is slower, but the tests are the same.
- Small calculations inside one crate, for example the checksum or the text
  layout of `edit`, can have normal unit tests. They do not replace the tests at
  the two places above.

There are no older tests of this kind in the repository. The two places are new.

### What the tests do not show

- **No real power failure.** The library test simulates it, and the QEMU test
  stops only QEMU. The host computer continues, so its disk still gets all the
  data that QEMU gave to it.
- **A disk that does not tell the truth.** When a disk says "flush is complete"
  and this is not correct, the last save can be lost.
- **The slow undo.** One undo in a test needed 1,453 ms, and the cause is not
  known.
- **Real computers.** All tests run in QEMU on Linux.
- **Large stores and long use.** The largest store in a test had 1.5 GB. Work
  for many months, with free blocks in many small groups, is not tested.

## Out of scope

- The disk limit for old versions, and "Delete forever". The disk format has a
  place for them.
- Desktop, windows, mouse, graphics, sound and network
- A real computer, and more than one processor core
- Programs from other systems, a compiler or a browser
- A window or a question in which a program asks for one more file
- Search, encryption, more than one user, and updates of the system
- More than one program at the same time, and a pipe between programs
- `cd`, scripts, and other keyboard layouts
- One answer for all remaining questions of an undo
- A command that checks the full disk
- A better method to share the versions of a text
- A private folder for each program
- A program that tells the store which part of a file changed
- An automatic restart of a service that failed

## Further notes

- When the disk is full, no change is possible, and this milestone has no
  command to make free space. The disk limit comes in the next milestone. With 1
  GiB, a text of 20 to 73 KiB can be saved about 30,000 times before this
  occurs.
- An undo cannot take back an effect outside the store, for example a sent
  message.
- A correct join of lines can still give a wrong meaning. Undo shows each joined
  file, and you can take back the undo.
- These parts are used by many others, so two changes to them must not occur at
  the same time: the message definitions and the script for the start image.