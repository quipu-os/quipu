# Quipu OS

Quipu is a new operating system in which you control each change and can undo
the changes of only one program.

- **Each change has an owner.** Quipu records which program made each change to
  a file or a setting.
- **Undo for one program.** You remove the changes of one program and keep all
  later work. Quipu asks only about the parts that are in conflict.
- **A program gets only what you open with it.** It cannot see or change your
  other files.

Quipu has its own microkernel, drivers and programs, and is written in Rust. The
name comes from the quipu of the Inca: a record of knots, where each cord holds
its own part.

## Status

The project is at its start. There is no system to run yet. The library that
keeps the files and their history is in [store](store), and its tests run on
Linux.

The first milestone is a text shell in a virtual machine (QEMU, 64-bit x86).
There, two programs change your files, and you undo the changes of only one.

## Build and test

You need [rustup](https://rustup.rs). It installs the correct Rust version from
`rust-toolchain.toml`.

```sh
cargo build --workspace
cargo test --workspace
```

## Documents

- [Specification of milestone 1](docs/specs/milestone-1.md): what the first
  version does, and how its parts work
- [Glossary](GLOSSARY.md): the words of this project
- [Coding conventions](docs/coding-conventions.md)
- [External code](docs/dependencies.md): each external crate, and why we use it
- [Releasing](docs/releasing.md): versions and release steps
- [Contributing](CONTRIBUTING.md)
- [Security](SECURITY.md)

## License

- The system has the license GPL-3.0-or-later. See [LICENSE](LICENSE).
- The libraries that programs use are in [libs](libs/README.md). They have the
  license MIT OR Apache-2.0, so that a program can have a different license.
