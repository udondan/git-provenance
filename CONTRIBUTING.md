# Contributing

## Setup

You need a Rust stable toolchain (rustup recommended),
[mise](https://mise.jdx.dev), which runs the tasks of `mise.toml`, and, for
the git hooks, [qlty](https://docs.qlty.sh/cli/quickstart), `jq`, Docker and
Python 3.

```sh
mise run hooks     # install the hooks that run the checks of CI
mise run lint      # cargo fmt --check and clippy with warnings as errors
mise run test      # all tests
mise run coverage  # check that the tests cover every changed line
```

`mise tasks` lists all tasks, like `build`, `release` and `run`. Arguments
after `--` go to the binary: `mise run run -- show HEAD`.

Where rustup is installed, the tasks and the hooks put its latest stable
toolchain first in PATH, like CI, also for clippy and rustfmt
(`scripts/stable-toolchain.sh`). An older toolchain, like Homebrew's, misses
new lints that then fail in CI.

## Git hooks

The pre-commit hook needs qlty and `jq`. Like CI, it blocks a commit on lint
findings, on code that `cargo fmt` would change and on code smells that are
new compared to `origin/main`. When the commit changes `.github/` or
`mise.toml`, it also runs actionlint (with shellcheck) and zizmor in the
versions of `mise.toml`, which needs mise.

The pre-push hook runs the check of `mise run coverage`. Like the patch status
of Codecov, it blocks a push if a changed line of a Rust file is executable
but no test runs it. It only runs when Rust files changed;
`git push --no-verify` skips it.

CI measures coverage on Linux, where llvm-cov counts lines that macOS does
not, like error paths after `?`. So `mise run coverage` measures in a Linux
container with the current stable toolchain (`scripts/coverage-linux.sh`).
The Docker volume `git-provenance-coverage-cargo` keeps the toolchain between
runs, and a volume per working tree, `git-provenance-coverage-target-<directory>`,
keeps its build. Remove the volume of a worktree when you remove the
worktree. To measure with the local toolchain and
[cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) instead, set
`GIT_PROVENANCE_COVERAGE=native`.

## Pull requests

- Every change goes through a pull request, also for maintainers.
- The title follows [Conventional Commits](https://www.conventionalcommits.org):
  pull requests are squash-merged and Release Please builds the changelog from
  the titles. `fix:` is only for bugs in the program itself; tooling, CI and
  dev dependencies use `chore:`, runtime dependencies `build(deps):`.
- Claude and Codex review every pull request. The review-loop gate turns green
  when both reviewed the newest commit and no review thread is open.
- The required check `required` of the Test workflow covers lint, tests,
  coverage, qlty, the workflow checks and CodeQL.

## Releases

Release Please opens a release pull request from the merged titles. Once it is
merged, the tag starts the Publish workflow: the crate goes to crates.io, the
binaries with signed checksums to the release, and the formula to the Homebrew
tap.
