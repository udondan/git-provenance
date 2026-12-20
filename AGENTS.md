# Notes for coding agents

Instructions for coding agents. `CLAUDE.md` is a symlink to this file.

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you change anything: its rules
for setup, tests and commits apply to agents too.

## Rules

- Every change goes through a pull request; nothing is pushed to `main`
  directly.
- Pull request titles follow Conventional Commits. `fix:` is only for bugs in
  the program itself; tooling, CI and dev dependencies use `chore:`, runtime
  dependencies `build(deps):`.
- Every line of code must be covered by a test (`mise run coverage`).
- Stamps must never contain secrets: no process arguments and no environment
  variables except the ones the README lists.
