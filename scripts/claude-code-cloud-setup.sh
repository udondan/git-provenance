#!/bin/bash
# Setup script for a cloud environment of Claude Code or Codex: installs the
# newest git-provenance and global git hooks. How to use it:
# https://github.com/udondan/git-provenance#claude-code-in-the-cloud
# https://github.com/udondan/git-provenance#codex-in-the-cloud
set -euo pipefail

case "$(uname -m)" in
x86_64) target=x86_64-unknown-linux-musl ;;
aarch64 | arm64) target=aarch64-unknown-linux-musl ;;
*)
	echo "git-provenance: no binary for $(uname -m)" >&2
	exit 0
	;;
esac
# The newest release: its checksums name the archives, version included.
base="https://github.com/udondan/git-provenance/releases/latest/download"
tmp=$(mktemp -d)
curl -fsSL -o "$tmp/SHA256SUMS.txt" "$base/SHA256SUMS.txt"
archive=$(grep -o "git-provenance-[0-9.]*-$target.tar.gz" "$tmp/SHA256SUMS.txt")
curl -fsSL -o "$tmp/$archive" "$base/$archive"
(cd "$tmp" && grep " $archive\$" SHA256SUMS.txt | sha256sum -c - >/dev/null)
tar xzf "$tmp/$archive" -C "$tmp" git-provenance
mkdir -p "$HOME/.local/bin"
install -m 755 "$tmp/git-provenance" "$HOME/.local/bin/git-provenance"
rm -rf "$tmp"

# Global hooks: one dispatcher under every hook name. It runs the hook of the
# repository first, then stamps after a commit and pushes the notes before a
# push. git-provenance never blocks a commit or a push.
mkdir -p "$HOME/.githooks"
cat >"$HOME/.githooks/dispatch" <<'HOOK'
#!/bin/sh
# Global git hooks (core.hooksPath). Git runs only these, so each one first
# runs the hook of the repository itself, then adds what git-provenance needs:
# a stamp after every commit and the notes before every push. git-provenance
# never blocks a commit or a push.
name=$(basename "$0")
local_hook="$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null)/hooks/$name"
GP="$(command -v git-provenance || echo "$HOME/.local/bin/git-provenance")"

case "$name" in
pre-push)
	refs=$(cat)
	if [ -x "$local_hook" ]; then
		printf '%s\n' "$refs" | "$local_hook" "$@" || exit $?
	fi
	if [ -x "$GP" ]; then
		printf '%s\n' "$refs" | "$GP" pre-push "$1" >/dev/null || true
	fi
	;;
post-commit)
	if [ -x "$local_hook" ]; then
		"$local_hook" "$@" || printf >&2 'warning: %s failed\n' "$local_hook"
	fi
	if [ -x "$GP" ]; then
		"$GP" stamp >/dev/null || true
	fi
	;;
*)
	if [ -x "$local_hook" ]; then
		exec "$local_hook" "$@"
	fi
	;;
esac
exit 0
HOOK
chmod 755 "$HOME/.githooks/dispatch"
for hook in applypatch-msg pre-applypatch post-applypatch pre-commit pre-merge-commit \
	prepare-commit-msg commit-msg post-commit pre-rebase post-checkout post-merge \
	pre-push post-rewrite push-to-checkout pre-auto-gc; do
	ln -sf dispatch "$HOME/.githooks/$hook"
done
git config --global core.hooksPath "$HOME/.githooks"
git config --global notes.rewriteRef refs/notes/meta
