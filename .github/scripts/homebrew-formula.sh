#!/usr/bin/env bash
# Prints the Homebrew formula for a release.
# Usage: homebrew-formula.sh <version> <directory with the archives>
set -euo pipefail

version=$1
dir=$2
base="https://github.com/udondan/git-provenance/releases/download/v$version"

# Prints the url and sha256 lines of the archive for a target.
archive() {
	local file="git-provenance-$version-$1.tar.gz"
	local sum
	sum=$(sha256sum "$dir/$file" | cut -d' ' -f1)
	printf '      url "%s/%s"\n      sha256 "%s"\n' "$base" "$file" "$sum"
}

cat <<FORMULA
# typed: false
# frozen_string_literal: true

class GitProvenance < Formula
  desc "Hidden, encrypted provenance stamps for git commits"
  homepage "https://github.com/udondan/git-provenance"
  version "$version"
  license "Apache-2.0"

  on_macos do
    on_arm do
$(archive aarch64-apple-darwin)
    end
    on_intel do
$(archive x86_64-apple-darwin)
    end
  end

  on_linux do
    on_arm do
$(archive aarch64-unknown-linux-musl)
    end
    on_intel do
$(archive x86_64-unknown-linux-musl)
    end
  end

  def install
    bin.install "git-provenance"
  end

  test do
    assert_match "git-provenance <command>", shell_output("#{bin}/git-provenance 2>&1", 2)
  end
end
FORMULA
