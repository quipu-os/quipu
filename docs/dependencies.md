# External code

Quipu OS has its own kernel, drivers, store and programs. An external crate is
permitted only for a small standard task, for example a checksum. External code
in the system gets the same trust as our own code, so each crate has a cost:
somebody must read it, and must read each new version.

Before you add a crate, add a row to this table. The row must answer: which task
does the crate do, and why do we not write this code ourselves? CI fails when a
crate in `Cargo.lock` has no reason here. This includes the crates that an
external crate brings with it.

| Crate | Reason |
| ----- | ------ |

There are no external crates now.

## Programs in the start image

| Program | Reason |
| ------- | ------ |
| Limine 12.12.0 | Loads the kernel from UEFI and from BIOS. Our own bootloader would be much code for two types of firmware, and a user does not see a difference. The build checks the SHA-256 of the release. |
