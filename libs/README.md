# Libraries for programs

This folder is for the libraries that programs use to work with Quipu OS:

- [messages](messages): the numbers and types of all kernel calls and messages.
  No other place defines them, so the kernel uses this library too.
- [program](program): the start of a program, a function for each kernel call, and
  lines for the log.

A program can have a license that is not the GPL. Thus each crate in this folder
has the license `MIT OR Apache-2.0`, and the user of a library selects one of the
two: [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).

A crate in this folder must not use a crate from a different folder of this
repository, because the other folders have the license GPL-3.0-or-later.
