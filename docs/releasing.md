# Releasing

A release puts the code of `develop` on `main` with a tag `vX.Y.Z`. The steps
below use version 0.1.0 as an example.

## Versions

- The full system has one version number. It is in one place: `version` in the
  section `[workspace.package]` of `Cargo.toml`.
- These parts are the public interface, because a change to them can break
  something for a user:
  - the interface for programs
  - the disk format
  - the shell commands
- Before 1.0, a change that breaks the public interface, or a new function,
  needs a new minor version (0.1.0 to 0.2.0). When there are only fixes, use a
  new patch version (0.1.0 to 0.1.1). A patch version never breaks the public
  interface.
- The version stays below 1.0 until the public interface is stable in real use.

## Before the release

- All pull requests for the release are merged into `develop`, and CI on
  `develop` is green.
- Find the version from the commits after the last tag. A `!` after the type
  shows a change that breaks the public interface, and `feat` shows a new
  function:

  ```sh
  git log --first-parent --format='- %s' v0.1.0..origin/develop
  ```

  Before the first release there is no tag. Then use `origin/develop` only.

## Steps

1. Make the release branch from `develop`:

   ```sh
   git fetch origin
   git switch -c release/0.1.0 --no-track origin/develop
   ```

2. Set the version in `Cargo.toml`, and run `cargo check` to update
   `Cargo.lock`.
3. Add the section of the release to `CHANGELOG.md`, from the list of commits.
   Put the changes that break something first, then the changes that a user of
   the last release can see.
4. Commit with the subject `chore(release): 0.1.0`, push the branch, and open a
   pull request into `main`. All checks must be green. Merge it with a merge
   commit, and not with a squash.
5. Tag the merge commit and push the tag:

   ```sh
   git fetch origin
   git tag -a v0.1.0 -m "Quipu OS 0.1.0" origin/main
   git push origin v0.1.0
   ```

6. Make a GitHub release from the tag, with the section of `CHANGELOG.md` as its
   text.
7. Merge `main` back into `develop` with a pull request and a merge commit. Then
   `develop` contains the tag. If the release branch is deleted after the merge
   into `main`, push it again at the merge commit first:

   ```sh
   git push origin origin/main:refs/heads/release/0.1.0
   ```

## Urgent fixes

When a fix cannot wait for `develop`, make a branch `hotfix/0.1.1` from `main`.
Do steps 2 to 7 with that branch and not with the release branch.
