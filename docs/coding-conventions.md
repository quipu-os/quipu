# Coding conventions

An error in the kernel or the store can stop all programs or destroy files. Thus
the rules are strict from the first line of code, and a tool checks a rule when
that is possible.

## Language

- The code uses stable Rust with one fixed version, which is in
  `rust-toolchain.toml`. Nightly Rust has more functions, but an update can
  break the build.
- Use the words of the [glossary](../GLOSSARY.md) for names. For example, a
  start of a program is a `run` and not a `process`.
- Write comments and documents in simple English: short sentences, active voice,
  and one meaning for each word.

## Automatic checks

- `rustfmt` formats all code.
- Clippy uses the groups `all` and `pedantic`, and a list of stricter rules in
  `Cargo.toml`. CI fails on each warning.
- Each crate has these lines in its `Cargo.toml`. Without them, the rules are
  off for that crate:

  ```toml
  [lints]
  workspace = true
  ```

- For an exception, use `#[expect(rule, reason = "...")]` on the smallest
  possible part. The compiler tells you when the exception is no longer
  necessary. `#[allow]` does not do this, so it is not permitted.
- To turn off a rule for all crates, change `Cargo.toml` and write the reason
  there.

## Unsafe code

- `unsafe` code is not permitted by default. Only a crate that touches hardware
  or memory directly can turn it on, with this line at the top of the crate:

  ```rust
  #![expect(unsafe_code, reason = "writes to the registers of the device")]
  ```

- Each `unsafe` block contains one unsafe operation. A `// SAFETY:` comment
  before the block says why the operation is correct.
- Put the unsafe code behind a small safe interface. The other code of the crate
  uses only this interface.

## Errors

- A function that can fail returns a `Result`. Each crate has its own error type,
  an `enum` with one variant for each cause that the caller can act on.
- Code that can stop the program is not permitted outside tests: `unwrap`,
  `expect`, `panic!`, `unreachable!`, `todo!`, and an index or a slice without a
  check. Use `get`, `?` or a pattern.

## Numbers

- A calculation that can become too large says what occurs then: `checked_add`,
  `saturating_add` or `wrapping_add`, and not `+`. The same rule is applicable
  to the other operators.
- Do not use `as` to convert a number, because it can lose data and gives no
  error. Use `from` when the conversion is always correct, and `try_from` when
  it can fail.

## Comments and documentation

- Each public item has a `///` description. It says what the item does for the
  caller, and which errors it can return.
- Other comments say why the code is as it is. They do not repeat the code.
- Each source file starts with its license, because the repository has two:
  `// SPDX-License-Identifier: GPL-3.0-or-later`, or
  `// SPDX-License-Identifier: MIT OR Apache-2.0` in `libs/`.

## Crates

- Code that is not only for development tools uses `core` first, then `alloc`.
  The kernel and the drivers have no standard library.
- Logic that does not touch hardware goes into a separate crate that also builds
  on Linux. Its tests then run without a virtual machine.
- An external crate needs a written reason in [External code](dependencies.md).

## Tests

- Write the test first, and see it fail.
- Test the public interface of a crate, and not its private steps.
- The name of a test says the rule that it checks, for example
  `external_crate_without_a_row_is_reported`.
- The fix of an error includes a test that fails without the fix.
