# git-provenance

[![crates.io](https://img.shields.io/crates/v/git-provenance)](https://crates.io/crates/git-provenance)
[![Test](https://github.com/udondan/git-provenance/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/udondan/git-provenance/actions/workflows/test.yml)
[![codecov](https://codecov.io/gh/udondan/git-provenance/graph/badge.svg)](https://codecov.io/gh/udondan/git-provenance)
[![Maintainability](https://qlty.sh/gh/udondan/projects/git-provenance/maintainability.svg)](https://qlty.sh/gh/udondan/projects/git-provenance)
[![License](https://img.shields.io/github/license/udondan/git-provenance)](https://github.com/udondan/git-provenance/blob/main/LICENSE)

Find out where a commit or pull request came from: which machine, which path, which worktree, which AI agent session, which automation.

When several machines, AI agent sessions and scheduled automations open pull requests in many repositories, it becomes hard to tell where a given PR was created. Sometimes a session that fixed a problem in one repository rolls the same fix out to twenty others. `git-provenance` attaches an encrypted provenance stamp to every commit, so you can trace it back later.

- **Not visible.** The stamp is stored as a [git note](https://git-scm.com/docs/git-notes) under `refs/notes/meta`. It is not part of the commit message, and GitHub does not display notes.
- **Encrypted.** Only the holder of the private key can read stamps. Machines that write stamps only need the public key.
- **No shared state.** No mapping file to sync between machines. The stamp travels with the repository.

## How it works

```text
post-commit hook ──► git-provenance stamp ──► git note on the commit (refs/notes/meta)
pre-push hook    ──► git-provenance pre-push ──► merges remote notes, pushes refs/notes/meta
you              ──► git-provenance show <PR URL> ──► decrypted stamps of the PR's commits
```

A stamp contains:

| Field | Content |
| --- | --- |
| `host` | label of the machine (`mac`, `pi`, `cloud`, …, from the config) |
| `hostname`, `user` | system hostname and user |
| `path` | top level of the working tree |
| `worktree`, `main_repo` | set when the commit was made in a linked worktree |
| `branch`, `remote` | current branch and `origin` URL |
| `env` | selected environment variables, see below |
| `procs` | names of the parent processes (e.g. `git`, `zsh`, `claude`, `cron`) |
| `ts` | Unix timestamp |

Recorded environment variables, if set:

- `GIT_PROVENANCE_TRIGGER`: set this in automations, e.g. `automation:hourly-deps`
- `GIT_PROVENANCE_INITIATOR`: set this when one session fans out work to other repositories, e.g. `owner/repo#123`. The stamps of the follow-up PRs then point back to the PR that started it.
- `CLAUDECODE`, `CLAUDE_CODE_SESSION_ID`, `CLAUDE_CODE_ENTRYPOINT`, `CLAUDE_CODE_SESSION_ATTENDED` (`0` when nobody watches the session, as in automations), `CLAUDE_CODE_CHILD_SESSION`: set by Claude Code. With the session ID and `path` you can resume the session: `cd <path> && claude --resume <id>`.
- `TERM_PROGRAM`, and whether the commit was made over SSH.

No other environment variables and no process arguments are recorded, so secrets don't end up in stamps.

## Encryption

Layers, inside out:

1. JSON, deflate-compressed, padded with random bytes to a multiple of 128 bytes, so the length gives nothing away.
2. [age](https://age-encryption.org) encryption with a hybrid post-quantum key (ML-KEM-768 with X25519) to your public key. This is the layer that protects the content.
3. Obfuscation: several rounds of splitting into chunks, reversing chunks, XOR with a separate keystream per chunk, bit rotation and shuffling; the salt hidden inside the data; base64 with a permuted alphabet; noise characters at fixed gaps.

The obfuscation layer adds no cryptographic strength. It hides the format: without it, every stamp would start with the recognisable age header. All of its parameters (number of rounds, order of the per-chunk steps, chunk sizes, alphabet, noise gaps, salt position) are derived from the secret `obf_key` of your installation, so the code being public does not reveal how your stamps are structured.

## Install

```sh
brew install udondan/software/git-provenance
# or
cargo install git-provenance
```

Binaries for Linux and macOS, with signed checksums, are attached to every
[release](https://github.com/udondan/git-provenance/releases).

### Shell completion

Homebrew installs the completion for bash, zsh and fish. It also completes `git provenance …`.

Without Homebrew, install a file that loads the script from `git-provenance`, so that it follows updates:

```sh
# bash, with the package bash-completion
mkdir -p ~/.local/share/bash-completion/completions
echo 'eval "$(git-provenance completion bash)"' > ~/.local/share/bash-completion/completions/git-provenance
# zsh, in a directory of your $fpath
printf '%s\n' '#compdef git-provenance' 'eval "$(git-provenance completion zsh)"' > "${fpath[1]}/_git-provenance"
# fish
echo 'git-provenance completion fish | source' > ~/.config/fish/completions/git-provenance.fish
```

## Setup

### 1. On the machine that reads stamps

```sh
git-provenance keygen mac
```

This creates `~/.config/git-provenance/`:

- `identity.txt`: the private key. Keep it on this machine only, and back it up: without it, existing stamps can't be read.
- `config.json`: the public key (`recipient`), the obfuscation key (`obf_key`) and the host label.

The keys are age's hybrid post-quantum keys. Version 0.1 used classic X25519 keys, which are no longer accepted: to upgrade, move `~/.config/git-provenance` aside, run `keygen` again and copy the new `config.json` to the machines that write stamps. Stamps written with the old key stay readable only with version 0.1 and the old key.

### 2. On every machine that writes stamps

Copy `config.json` (not `identity.txt`) to `~/.config/git-provenance/config.json` and change `host_label`.

Where no config file is possible, for example in a cloud sandbox, use environment variables instead:

```sh
export GIT_PROVENANCE_RECIPIENT=age1pq1...
export GIT_PROVENANCE_OBF_KEY=<64 hex chars>
export GIT_PROVENANCE_HOST_LABEL=cloud
```

The config directory can be moved with `GIT_PROVENANCE_HOME`, the notes ref with `notes_ref` or `GIT_PROVENANCE_NOTES_REF` (default `meta`).

#### Write the notes through the GitHub API

By default the notes are pushed with git. Where that does not work, for example behind a git proxy that only lets branches through, set a GitHub token:

```sh
export GIT_PROVENANCE_GITHUB_TOKEN=github_pat_...
```

or add it as `github_token` to `config.json`. The environment variable wins; set it to an empty value to turn the token of the config file off. `GITHUB_TOKEN` and `GH_TOKEN` are not used.

With a token, `pre-push` writes the notes of GitHub repositories through the API and never with git. This needs `curl`. Remotes on other hosts are still pushed to with git.

- Use a [fine-grained token](https://github.com/settings/personal-access-tokens) with the permission *Contents: Read and write*, limited to the repositories you need.
- The token is stored in plain text in `config.json`. Keep the file private when you copy it (`chmod 600`).
- The requests go straight to `api.github.com` and ignore proxy settings such as `HTTPS_PROXY`.
- A remote on `localhost` or `127.0.0.1` is taken for a git proxy in front of GitHub: the last two parts of its path are the owner and the repository.
- The API cannot write to an empty repository. The notes of the first push are added by the next one, like all notes that are missing on GitHub.

`show` still reads pull requests with `gh` and its login.

### 3. Git hooks

Use global hooks via `core.hooksPath`:

```sh
git config --global core.hooksPath ~/.githooks
git config --global notes.rewriteRef refs/notes/meta   # keep stamps on amend and rebase
```

`~/.githooks/post-commit`:

```sh
#!/bin/sh
GP="$(command -v git-provenance)"
if [ -x "$GP" ]; then
  "$GP" stamp >/dev/null || true
fi
```

`~/.githooks/pre-push`:

```sh
#!/bin/sh
REFS="$(cat)"
GP="$(command -v git-provenance)"
if [ -x "$GP" ]; then
  printf '%s\n' "$REFS" | "$GP" pre-push "$1" >/dev/null || true
fi
```

Make both executable:

```sh
chmod +x ~/.githooks/post-commit ~/.githooks/pre-push
```

Both never fail, so a missing binary or config never blocks a commit or push. Errors still show as a one-line warning and are appended to `log` in the config directory, for example a notes push that a proxy refused.

A rebase that `notes.rewriteRef` does not see, such as *Update branch* on GitHub, gives a commit a new id. `stamp` therefore also files the stamp under the patch id of the commit, and `show` falls back to it, so a rebased commit with the same changes still shows its stamp. Commits without changes have no patch id.

Note that a global `core.hooksPath` hides the hooks in `.git/hooks` of each repository; call them from your global hooks if you need them. Repositories that set their own `core.hooksPath` (husky, lefthook) don't run the global hooks at all.

### Claude Code in the cloud

Cloud sessions of [Claude Code](https://claude.ai/code) start on a fresh machine, so the binary, the hooks and the configuration come from the [cloud environment](https://code.claude.com/docs/en/cloud-environments). On your own machine Claude Code needs no extra setup: its commits run the hooks from step 3.

1. On [claude.ai/code](https://claude.ai/code), open the environment selector below the message box. Select **New environment**, or the settings icon next to an existing one.
2. Paste the content of [`claude-code-cloud-setup.sh`](https://github.com/udondan/git-provenance/blob/main/scripts/claude-code-cloud-setup.sh) into **Setup script**. It installs the newest release and global hooks that also run the hooks of the repository.
3. Add these lines to **Environment variables**, with `recipient` and `obf_key` from the `config.json` of the machine that reads the stamps:

   ```sh
   GIT_PROVENANCE_RECIPIENT=age1pq1...
   GIT_PROVENANCE_OBF_KEY=<64 hex chars>
   GIT_PROVENANCE_HOST_LABEL=cloud
   GIT_PROVENANCE_GITHUB_TOKEN=github_pat_...
   ```

4. Save, start a new session and let it push a commit to a pull request. Then check the stamp on the machine that reads stamps:

   ```sh
   git-provenance show https://github.com/owner/repo/pull/12
   ```

The token is required here: the git proxy of the cloud accepts only branches and refuses the notes with a 403. [Write the notes through the GitHub API](#write-the-notes-through-the-github-api) lists the permission it needs.

- Everyone who can use the environment can read its variables, the token included. Limit the token to the repositories you need, and don't add it to a shared environment. **Network secrets** can't hold it, because git-provenance itself has to read it.
- The default network access is enough. A custom one has to allow `github.com`, `release-assets.githubusercontent.com` and `api.github.com`.
- The result of the setup script is cached, so a new release arrives only when the cache expires after about two days. To get it at once, change the script, for example a comment, and start a new session.
- If the download fails, the script fails too, and the session may not start.

## Usage

```sh
git-provenance show https://github.com/owner/repo/pull/12   # all commits of a PR (uses gh)
git-provenance show owner/repo#12
git-provenance show HEAD                                    # a commit in the current repository
git-provenance decode '<stamp>'                             # a raw stamp
git-provenance stamp --print                                # print a stamp for HEAD without storing it
git-provenance --version                                    # the version; --help lists all commands
```

Because the binary is called `git-provenance`, `git provenance show …` works as well.

Stamps are attached to the commits of the pull request. After a squash merge the commit on the main branch has no stamp, but the PR keeps its original commits, so `show <PR URL>` still works.

## License

[Apache-2.0](https://github.com/udondan/git-provenance/blob/main/LICENSE)
