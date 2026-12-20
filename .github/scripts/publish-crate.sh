#!/usr/bin/env bash
# Publishes the crate unless its version is on crates.io already, so a run
# that is started again does not fail.
set -euo pipefail

CRATE=git-provenance

# Path of a crate in the sparse index, see
# https://doc.rust-lang.org/cargo/reference/registry-index.html#index-files
index_path() {
	local name=$1
	case ${#name} in
	1) echo "1/$name" ;;
	2) echo "2/$name" ;;
	3) echo "3/${name:0:1}/$name" ;;
	*) echo "${name:0:2}/${name:2:2}/$name" ;;
	esac
}

published() {
	curl -fsS "https://index.crates.io/$(index_path "$CRATE")" 2>/dev/null |
		jq -e --arg v "$1" 'select(.vers == $v)' >/dev/null
}

version=$(cargo metadata --no-deps --format-version 1 | jq -r --arg c "$CRATE" '.packages[] | select(.name == $c) | .version')
if published "$version"; then
	echo "$CRATE $version is on crates.io already"
	exit 0
fi
cargo publish --locked
