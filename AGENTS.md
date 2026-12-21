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

## Layout

- `src/main.rs`: the binary; builds a `Ctx` from the process and calls `run`.
- `src/lib.rs`: `Ctx` (config directory, working directory, environment, path
  of `gh`) and the dispatch of the subcommands. Every program runs with the
  environment of the `Ctx` only, so tests control it completely.
- `src/keygen.rs`: `keygen`, with `--profile` and `--rotate`.
- `src/commands.rs`: `stamp`, `pre-push`, `show`, `decode`.
- `src/resume.rs`: `resume`: finds the newest agent session of a branch or pull
  request, checks whether it can continue here and starts the agent.
- `src/notes.rs`: the notes of commits, local and on `origin`.
- `src/completion.rs`, `src/completions/`: `completion` and the scripts it
  prints; add new commands and flags to each script.
- `src/payload.rs`: what a stamp records; `RECORDED_ENV` is the complete list
  of environment variables that go in. Add new ones at the end only.
- `src/pack.rs`: the compact binary form of a record, with a fixed dictionary.
- `src/seal.rs`: the keys, padding and encryption. `src/vectors.txt` has a
  stamp of every method that has to stay readable.
- `src/alphabet.rs`: base64 with the characters in any order.
- `src/config.rs`: `config.json`, the environment and the profiles.
- `src/obf.rs`: the obfuscation layer. In `full`, every parameter comes from
  the key; nothing about the layout of a stamp may be fixed in the code.
- `src/github.rs`: the notes of a pull request, read through `gh`.
- `tests/cli.rs`: end-to-end tests with temporary keys, repositories, bare
  remotes and a fake `gh`.
