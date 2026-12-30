# Contributing

Thank you for your interest in Quipu OS. The project is at its start, and its
design still changes. Please open an issue before you write a large change, so
that your work is not lost.

## Make a change

1. Make a branch from `develop`. Its name starts with the type of the change, for
   example `feature/disk-driver`, `fix/lost-update`, `perf/block-cache` or
   `ci/faster-build`.
2. Write the code and its tests. Follow the
   [coding conventions](docs/coding-conventions.md).
3. Run the same checks as CI:

   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo clippy --package kernel --target x86_64-unknown-none --locked -- -D warnings
   cargo clippy --package kernel --target x86_64-unknown-none --features tests --locked -- -D warnings
   cargo clippy --package launcher --package drivers --package programs --package kernel-tests --target x86_64-unknown-none --locked -- -D warnings
   cargo clippy --package program --target x86_64-unknown-none --locked -- -D warnings
   RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
   RUSTDOCFLAGS="-D warnings" cargo doc --package program --target x86_64-unknown-none --no-deps --locked
   cargo test --workspace --locked
   cargo xtask test
   cargo xtask deps
   ```

4. Open a pull request into `develop`. One pull request does one thing.

## Commits and pull request titles

Commits follow [Conventional Commits](https://www.conventionalcommits.org):
`type(scope): summary`, for example `feat(store): add safe save`. A `!` after the
type or scope shows that the change breaks the
[public interface](docs/releasing.md#versions).

A pull request into `develop` becomes one commit, and its title becomes the
commit message. Thus the title follows the same rule.

## Branches

| Branch | Use | Merges into |
| ------ | --- | ----------- |
| `main` | Releases only, with tags `vX.Y.Z` | |
| `develop` | The next release | |
| `feature/*`, `fix/*`, `perf/*`, `ci/*` | One change | `develop`, with a squash |
| `release/*`, `hotfix/*` | A release | `main`, then back into `develop`, with a merge commit |

## License of your contribution

Your contribution has the license of the folder that it is in: MIT OR Apache-2.0
in `libs/`, and GPL-3.0-or-later in all other folders.
