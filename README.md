# git-provenance

[![crates.io](https://img.shields.io/crates/v/git-provenance)](https://crates.io/crates/git-provenance)
[![Test](https://github.com/udondan/git-provenance/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/udondan/git-provenance/actions/workflows/test.yml)
[![codecov](https://codecov.io/gh/udondan/git-provenance/graph/badge.svg)](https://codecov.io/gh/udondan/git-provenance)
[![Maintainability](https://qlty.sh/gh/udondan/projects/git-provenance/maintainability.svg)](https://qlty.sh/gh/udondan/projects/git-provenance)
[![License](https://img.shields.io/github/license/udondan/git-provenance)](https://github.com/udondan/git-provenance/blob/main/LICENSE)

Find out where a commit or pull request came from: which machine, which path, which worktree, which AI agent session, which automation.

When several machines, AI agent sessions and scheduled automations open pull requests in many repositories, it becomes hard to tell where a given PR was created. Sometimes a session that fixed a problem in one repository rolls the same fix out to twenty others. `git-provenance` attaches an encrypted provenance stamp to every commit, so you can trace it back later.

- **Not visible.** The stamp is stored as a [git note](https://git-scm.com/docs/git-notes) under `refs/notes/meta`. It is not part of the commit message, and GitHub does not display notes.
- **Encrypted.** You choose [the method](#encryption-methods): a shared key for the smallest stamps, or a key pair, so that machines that write stamps can't read them.
- **Small.** About 280 characters per commit by default.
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
- `CLAUDE_CODE_REMOTE_SESSION_ID`: set by Claude Code in the cloud. It leads to the session in the browser and brings it into your terminal, see [below](#example).
- `CODEX_THREAD_ID`, `CODEX_SANDBOX` (set when the commit was made inside the sandbox): set by Codex. Resume the session with `cd <path> && codex resume <CODEX_THREAD_ID>`.
- `TERM_PROGRAM`, and whether the commit was made over SSH.

No other environment variables and no process arguments are recorded, so secrets don't end up in stamps.

### Example

A pull request with one commit, which a Claude Code session made in a worktree. This is all that others see in the note, with the default encryption and obfuscation:

```console
$ git notes --ref=refs/notes/meta show HEAD
u_aebgilkD_ZZGxqyYcdUYqP4FS7j2oJYNyaxgRvrsRt3AUKBcIMcaJ5Zz3m6_LDfzZyULzmtUbQYUpF_YlrRMOCrvBIsTiibcawE4SbW6VYm5UdoC9NHuLuNX4p1TdwgwxYlllkF8TZ9okxcQ3CPpSE4TlqvP-irBwvUBAKHoCwgh0ArkrjtLNVwcuZOBTKnGNjk0UeMA7adQjFKv_CHZ7ILKvGc_veKvyyUUe
```

With your key, `show` decrypts it. Give it the URL of the pull request, and it lists the stamps of all its commits:

```console
$ git-provenance show https://github.com/example/shop/pull/12
0a255a1fcc2ce909896b3627cf5d74a39ef3d7b4
{
  "branch": "fix/login",
  "commit": "0a255a1fcc2ce909896b3627cf5d74a39ef3d7b4",
  "env": {
    "CLAUDECODE": "1",
    "CLAUDE_CODE_ENTRYPOINT": "cli",
    "CLAUDE_CODE_SESSION_ID": "3f0c9a52-7d1e-4b86-9c35-e2a4d8b6f017",
    "TERM_PROGRAM": "iTerm.app"
  },
  "host": "mac",
  "hostname": "janes-macbook.local",
  "main_repo": "/Users/jane/code/shop",
  "path": "/Users/jane/code/shop/.claude/worktrees/fix-login",
  "procs": [
    "git",
    "zsh",
    "claude"
  ],
  "remote": "https://github.com/example/shop.git",
  "ts": 1797844930,
  "user": "jane",
  "v": 1,
  "worktree": true
}
```

In a clone of the repository, a branch or a commit works as well. For a branch, `show` prints the stamp of its last commit:

```sh
git-provenance show fix/login
git-provenance show 0a255a1
```

To continue the session that made the commit, go to `path` on the machine named in `host` and resume it by its ID. For Claude Code, that is `CLAUDE_CODE_SESSION_ID`:

```sh
cd /Users/jane/code/shop/.claude/worktrees/fix-login
claude --resume 3f0c9a52-7d1e-4b86-9c35-e2a4d8b6f017
```

A commit made by Codex has `CODEX_THREAD_ID` instead:

```sh
cd /Users/jane/code/shop
codex resume 01a297df-5c3e-7a10-8d42-6b9f0e1c7a35
```

A session in the cloud has `CLAUDE_CODE_REMOTE_SESSION_ID` as well. Replace `cse_` at its start by `session_`, then open it in the browser or, in a clone of the repository, continue it in your terminal:

```sh
open https://claude.ai/code/session_01HJKLMNOPQRSTUVWXYZ
claude --teleport session_01HJKLMNOPQRSTUVWXYZ
```

A chat in the cloud of Codex opens from any directory:

```sh
codex resume --cloud 01a297df-5c3e-7a10-8d42-6b9f0e1c7a35
```

To do all of this in one step, add this function to your `~/.bashrc` or `~/.zshrc`. It needs [jq](https://jqlang.org):

```bash
# Resumes the agent session that made the newest commit of a pull request.
resume-pr() (
  stamp=$(git-provenance show "$1" | grep '^[{} ]' |
    jq -s 'map(select(.env | .CLAUDE_CODE_SESSION_ID // .CODEX_THREAD_ID)) | max_by(.ts) // empty')
  [ -n "$stamp" ] || { echo "no agent session found" >&2; exit 1; }
  field() { jq -r "$1 // empty" <<<"$stamp"; }

  # A session in the cloud: its path does not exist here.
  cloud=$(field .env.CLAUDE_CODE_REMOTE_SESSION_ID)
  if [ -n "$cloud" ]; then
    cloud=${cloud/#cse_/session_}
    echo "https://claude.ai/code/$cloud"
    claude --teleport "$cloud"
    exit
  fi

  # The same for Codex, recognized by the host label of its cloud environment.
  if [ "$(field .host)" = codex-cloud ]; then
    codex resume --cloud "$(field .env.CODEX_THREAD_ID)"
    exit
  fi

  # The worktree may be gone already: use the main checkout then.
  cd "$(field .path)" 2>/dev/null || cd "$(field '.main_repo // .path')" || exit

  claude=$(field .env.CLAUDE_CODE_SESSION_ID)
  if [ -n "$claude" ]; then
    claude --resume "$claude"
  else
    codex resume "$(field .env.CODEX_THREAD_ID)"
  fi
)
```

```sh
resume-pr https://github.com/example/shop/pull/12
```

A local session can be resumed only on the machine where it ran. For a cloud session of Claude Code, run `resume-pr` in a clone of the repository without uncommitted changes, logged in to the claude.ai account of the session. Stamps written by version 0.3.1 or older don't have the ID of the cloud session. A stamp does not say whether Codex ran in the cloud, so the function goes by the host label `codex-cloud` from [the setup](#codex-in-the-cloud): change it there if you use another one. If Claude Code started Codex, it resumes the session of Claude Code.

## Encryption

You choose how stamps are encrypted and how their format is hidden, with two options of `keygen`. The sizes are characters per stamp, for a commit of a Claude Code session in a worktree; long paths and branch names add to them.

### Encryption methods

| `--encryption` | Method | Size | Who can read stamps | Safe against quantum computers |
| --- | --- | --- | --- | --- |
| `symmetric` (default) | ChaCha20-Poly1305 with a shared 256-bit key | 274 | every machine that writes stamps | yes |
| `x25519` | HPKE with X25519 and ChaCha20-Poly1305 | 300 | only the holder of the private key | no |
| `pq` | HPKE with X-Wing (ML-KEM-768 and X25519) and ChaCha20-Poly1305 | 1751 | only the holder of the private key | yes |
| `none` | no encryption | 235 | everyone who can read the repository | – |

Which one to use:

- **`symmetric`**: all machines that write stamps are yours, and you trust them equally. One key writes and reads, so a machine or cloud environment that leaks its `config.json` leaks the content of all stamps.
- **`x25519`**: some machines should write stamps but not read them. Nobody can break it today. But notes in a public repository can be copied now and decrypted once a large quantum computer exists.
- **`pq`**: the same, and stamps have to stay secret for decades. The post-quantum key exchange alone takes 1120 bytes in every stamp, that is why it is six times as large.
- **`none`**: only for repositories where everyone may know your user name, paths, host names and session IDs. Obfuscation does not change that.

Older does not simply mean smaller and weaker. X25519 is older than ML-KEM and much smaller, and safe except against quantum computers. RSA is older still, but needs at least 256 bytes per stamp and falls to quantum computers as well, so it is not offered.

### Obfuscation levels

| `--obfuscation` | Effect | Additional size |
| --- | --- | --- |
| `light` (default) | XOR with a keystream and base64 with a permuted alphabet, both derived from the `obf_key` of your installation. All your stamps start with the same character. | none |
| `full` | Several rounds of splitting into chunks, reversing, XOR, bit rotation and shuffling, a hidden salt, and noise characters. Everything about it depends on `obf_key`, and no two stamps have the same structure. | about 20 %, depending on `obf_key` |
| `none` | Plain base64url. Needs no `obf_key`. | none |

Obfuscation adds no cryptographic strength. It only hides that a note is a stamp of git-provenance; the encryption protects the content.

### Format

Inside out:

1. The fields in a compact binary form: commit and session ID as raw bytes, everything else deflate-compressed with a built-in dictionary.
2. Padding to a multiple of 16 bytes, so that the length tells little, and the encryption. With `none`, both are left out.
3. The obfuscation, and base64.

### Change the method

```sh
git-provenance keygen --rotate --encryption x25519
```

This writes a new key into `config.json` and keeps everything you don't name: obfuscation, host label, notes ref and token. The old key stays in `identity.txt`, so this machine still reads the stamps written before. Copy the new `config.json` to the other machines afterwards, and update `GIT_PROVENANCE_KEY` where you use environment variables: until then, those machines and sessions that are still running write stamps with the old key. Without `--encryption` it replaces the key and keeps the method, for example after a key was leaked. Stamps that were already pushed stay readable with the leaked key.

`--rotate --profile <name>` does the same for the key of a [profile](#different-methods-per-project).

To change only the obfuscation, set `obfuscation` in `config.json` on every machine. If there is no `obf_key` yet, because it was `none` from the start, run `keygen --rotate --obfuscation light` instead, which creates one, and distribute the new `config.json`. Stamps of every level stay readable as long as `obf_key` stays the same.

### Different methods per project

`config.json` can hold several keys: the default one, and named profiles for repositories that need something else.

```sh
git-provenance keygen --profile secret --encryption pq   # add a profile
git config provenance.profile secret                     # use it in this repository
```

The choice is stored in `.git/config`. It applies to all worktrees of the clone and is not pushed, so a repository you clone can't change how your stamps are encrypted. For all repositories below a directory, put it into a file that your `~/.gitconfig` includes:

```ini
[includeIf "gitdir:~/Code/work/"]
  path = ~/.gitconfig-work      # contains: [provenance] profile = secret
```

`GIT_PROVENANCE_PROFILE` overrides the git config; an empty value selects the default key. If the profile is missing in `config.json`, `stamp` fails instead of using the default key, which may protect less. With `GIT_PROVENANCE_KEY` there are no profiles: choose the method per environment there.

In `config.json` a profile has its own `key` and, if they differ from the default, `obfuscation` and `obf_key`. Everything else is shared:

```json
{
  "key": "symmetric:...",
  "obfuscation": "light",
  "obf_key": "...",
  "profiles": {
    "secret": { "key": "pq:..." }
  }
}
```

When you copy `config.json` to another machine, remove the profiles it does not need. The key of a `symmetric` one reads stamps.

### Which stamps can be read

`show` and `decode` need no setting: they try every key of `identity.txt` and `config.json`, with all methods and obfuscation levels. This covers all profiles and the keys that `--rotate` replaced.

To read the stamps of a separate setup, one with its own `keygen`, append its `identity.txt` to yours. The file also contains the `obf_key`, as a line `obf:...`, so it is all you need to read stamps.

Stamps without encryption are always read and marked `(not encrypted)`. Everyone who can push notes can forge them.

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

Without Homebrew, load the script from `git-provenance` when the shell starts, so that it follows updates:

```sh
# bash, with the package bash-completion
mkdir -p ~/.local/share/bash-completion/completions
echo 'eval "$(git-provenance completion bash)"' > ~/.local/share/bash-completion/completions/git-provenance
# zsh; has to come after compinit
echo 'eval "$(git-provenance completion zsh)"' >> ~/.zshrc
# fish
echo 'git-provenance completion fish | source' > ~/.config/fish/completions/git-provenance.fish
```

## Setup

### 1. On the machine that reads stamps

```sh
git-provenance keygen mac
```

This creates `~/.config/git-provenance/`:

- `identity.txt`: everything that is needed to read stamps. Keep it on this machine only, and back it up: without it, existing stamps can't be read.
- `config.json`: the key that writes stamps (`key`), the obfuscation (`obfuscation`, `obf_key`) and the host label. With the default encryption `symmetric`, its key also reads stamps, so keep this file secret, too.

Add `--encryption` and `--obfuscation` to choose [other methods](#encryption), for example `keygen mac --encryption pq --obfuscation full`.

#### Upgrade from version 0.2 or older

The format of the stamps and the keys changed. Version 0.3 can't read older stamps, and older versions can't read new ones. Update git-provenance on all machines, move `~/.config/git-provenance` aside, run `keygen` again and copy the new `config.json` to the machines that write stamps. Where you use environment variables, replace `GIT_PROVENANCE_RECIPIENT` by `GIT_PROVENANCE_KEY`. Older stamps stay readable only with version 0.2 and the old directory, for example with `GIT_PROVENANCE_HOME`.

### 2. On every machine that writes stamps

Copy `config.json` (not `identity.txt`) to `~/.config/git-provenance/config.json` and change `host_label`.

Where no config file is possible, for example in a cloud sandbox, use environment variables instead:

```sh
export GIT_PROVENANCE_KEY=symmetric:...        # `key` of config.json
export GIT_PROVENANCE_OBF_KEY=<64 hex chars>
export GIT_PROVENANCE_HOST_LABEL=cloud
```

If the obfuscation is not `light`, also set `GIT_PROVENANCE_OBFUSCATION`. It overrides `config.json` as well.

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

### Codex

Commits of the [Codex](https://learn.chatgpt.com/codex) CLI run the hooks from step 3 as well, without extra setup.

- The sandbox `workspace-write` protects `.git`, so Codex can't commit in it unless you approve the command or make `.git` writable. That is independent of git-provenance.
- Pushing needs network access, for the notes as well as for the branch.
- On macOS the sandbox blocks `ps`, so `procs` is empty for commits made inside it. `CODEX_THREAD_ID` still identifies the session.
- When Claude Code starts Codex, the stamp has the sessions of both.

### Claude Code in the cloud

Cloud sessions of [Claude Code](https://claude.ai/code) start on a fresh machine, so the binary, the hooks and the configuration come from the [cloud environment](https://code.claude.com/docs/en/cloud-environments). On your own machine Claude Code needs no extra setup: its commits run the hooks from step 3.

1. On [claude.ai/code](https://claude.ai/code), open the environment selector below the message box. Select **New environment**, or the settings icon next to an existing one.
2. Paste the content of [`cloud-setup.sh`](https://github.com/udondan/git-provenance/blob/main/scripts/cloud-setup.sh) into **Setup script**. It installs the newest release and global hooks that also run the hooks of the repository.
3. Add these lines to **Environment variables**, with `key` and `obf_key` from the `config.json` of the machine that reads the stamps:

   ```sh
   GIT_PROVENANCE_KEY=symmetric:...
   GIT_PROVENANCE_OBF_KEY=<64 hex chars>
   GIT_PROVENANCE_HOST_LABEL=cloud
   GIT_PROVENANCE_GITHUB_TOKEN=github_pat_...
   ```

4. Save, start a new session and let it push a commit to a pull request. Then check the stamp on the machine that reads stamps:

   ```sh
   git-provenance show https://github.com/owner/repo/pull/12
   ```

The token is required here: the git proxy of the cloud accepts only branches and refuses the notes with a 403. [Write the notes through the GitHub API](#write-the-notes-through-the-github-api) lists the permission it needs.

- Everyone who can use the environment can read its variables, the token included. With the encryption `symmetric` they can also read all your stamps; `x25519` and `pq` avoid that. Limit the token to the repositories you need, and don't add it to a shared environment. **Network secrets** can't hold it, because git-provenance itself has to read it.
- The default network access is enough. A custom one has to allow `github.com`, `release-assets.githubusercontent.com` and `api.github.com`.
- The result of the setup script is cached, so a new release arrives only when the cache expires after about two days. To get it at once, change the script, for example a comment, and start a new session.
- If the download fails, the script fails too, and the session may not start.

### Codex in the cloud

New chats of a [Codex cloud environment](https://learn.chatgpt.com/codex/environments/cloud-environments) start from the file system that the environment had when it was published. So git-provenance is installed once, in the setup chat of the environment, and published with it.

1. In the settings of the environment, add these lines to the environment variables, with `key` and `obf_key` from the `config.json` of the machine that reads the stamps:

   ```sh
   GIT_PROVENANCE_KEY=x25519:...
   GIT_PROVENANCE_OBF_KEY=<64 hex chars>
   GIT_PROVENANCE_HOST_LABEL=codex-cloud
   ```

2. In the setup chat, ask Codex to run the setup script. It is the same one as for Claude Code and installs the newest release and global hooks:

   ```sh
   git clone --depth 1 https://github.com/udondan/git-provenance /tmp/git-provenance
   bash /tmp/git-provenance/scripts/cloud-setup.sh
   ```

3. Save and publish the environment, start a new chat in it and let it push a commit to a pull request. Then check the stamp with `git-provenance show <PR URL>`. `CODEX_THREAD_ID` is the ID in the URL of the chat.

- Don't rely on the install script field alone: in a test, publishing the environment did not run it, and new chats had no hooks.
- No GitHub token is needed, because git can push the notes here. Don't set `GIT_PROVENANCE_GITHUB_TOKEN`: the API requests ignore the proxy that the cloud requires, so they fail.
- The default network access is enough.
- Every chat can read the variables. With the encryption `symmetric` that is enough to read all your stamps; with `x25519` or `pq`, `key` is only the public key.
- To update git-provenance, run the script again in the setup chat and publish the environment again. Chats that already exist keep the old version.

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
