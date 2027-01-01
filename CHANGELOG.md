# Changelog

## [1.0.1](https://github.com/udondan/git-provenance/compare/v1.0.0...v1.0.1) (2027-01-01)


### Dependencies

* **deps:** update rust crate flate2 to v1.2.0 ([#68](https://github.com/udondan/git-provenance/issues/68)) ([ffcf94c](https://github.com/udondan/git-provenance/commit/ffcf94c62cec716d68db682fdd4738b127370d44))

## [1.0.0](https://github.com/udondan/git-provenance/compare/v0.3.3...v1.0.0) (2026-12-21)


### Documentation

* explain resuming cloud sessions and where Codex environments are ([#50](https://github.com/udondan/git-provenance/issues/50)) ([3339b65](https://github.com/udondan/git-provenance/commit/3339b6501454fcee6ea0dcbf6bb56c18080881a2))

## [0.3.3](https://github.com/udondan/git-provenance/compare/v0.3.2...v0.3.3) (2026-12-21)


### Features

* resume the agent session of a branch or pull request ([#45](https://github.com/udondan/git-provenance/issues/45)) ([a128df0](https://github.com/udondan/git-provenance/commit/a128df0c1e7a52a8227aae0ce8a3fe09de295c8e))

## [0.3.2](https://github.com/udondan/git-provenance/compare/v0.3.1...v0.3.2) (2026-12-21)


### Features

* record the ID of Claude Code cloud sessions ([#42](https://github.com/udondan/git-provenance/issues/42)) ([447c72b](https://github.com/udondan/git-provenance/commit/447c72b75d329d9087e0b2660650acb70be63e6c))

## [0.3.1](https://github.com/udondan/git-provenance/compare/v0.3.0...v0.3.1) (2026-12-21)


### Features

* record Codex sessions in stamps ([#38](https://github.com/udondan/git-provenance/issues/38)) ([2c4317c](https://github.com/udondan/git-provenance/commit/2c4317c5a8dfbbac758810299c19e42abf2dff05))

## [0.3.0](https://github.com/udondan/git-provenance/compare/v0.2.3...v0.3.0) (2026-12-21)


### ⚠ BREAKING CHANGES

* Stamps and keys of version 0.2 and older can't be read. Run `keygen` again and distribute the new config.json. The environment variable GIT_PROVENANCE_RECIPIENT is replaced by GIT_PROVENANCE_KEY.

### Features

* compact stamps with selectable encryption and obfuscation ([#34](https://github.com/udondan/git-provenance/issues/34)) ([17a77fa](https://github.com/udondan/git-provenance/commit/17a77fa8c238ec952c461a4e48a5cdd0d8f92a7a))
* profiles for different encryption per project ([#36](https://github.com/udondan/git-provenance/issues/36)) ([381a515](https://github.com/udondan/git-provenance/commit/381a515a0a481871aae5e1f9645bd5a045d42bca))

## [0.2.3](https://github.com/udondan/git-provenance/compare/v0.2.2...v0.2.3) (2026-12-20)


### Features

* add shell completion, --version and --help ([#30](https://github.com/udondan/git-provenance/issues/30)) ([143f9a0](https://github.com/udondan/git-provenance/commit/143f9a0ec61853b5d962c779640ac8b814ce3e85))

## [0.2.2](https://github.com/udondan/git-provenance/compare/v0.2.1...v0.2.2) (2026-12-20)


### Features

* push notes through the GitHub API with a token ([#25](https://github.com/udondan/git-provenance/issues/25)) ([82b48a1](https://github.com/udondan/git-provenance/commit/82b48a1ab3fb055d3ab94d4f696f6e5a2c26d9da))

## [0.2.1](https://github.com/udondan/git-provenance/compare/v0.2.0...v0.2.1) (2026-12-20)


### Features

* find stamps after a rebase and log failures ([#20](https://github.com/udondan/git-provenance/issues/20)) ([f331e45](https://github.com/udondan/git-provenance/commit/f331e4541f5d54945086d4797ba9dc5adf3c1bc8))

## [0.2.0](https://github.com/udondan/git-provenance/compare/v0.1.0...v0.2.0) (2026-12-20)


### ⚠ BREAKING CHANGES

* encrypt stamps with post-quantum age keys ([#19](https://github.com/udondan/git-provenance/issues/19))

### Features

* encrypt stamps with post-quantum age keys ([#19](https://github.com/udondan/git-provenance/issues/19)) ([58594a2](https://github.com/udondan/git-provenance/commit/58594a2c77742fb7b74c483f669029cbec730086))


### Dependencies

* **deps:** update age, hkdf, rand and sha2 ([#18](https://github.com/udondan/git-provenance/issues/18)) ([dbed5c6](https://github.com/udondan/git-provenance/commit/dbed5c65763cb3d05be375886092d71242e1e2c3))
* **deps:** update rust crate chacha20 to v0.10.2 ([#12](https://github.com/udondan/git-provenance/issues/12)) ([b0fe46b](https://github.com/udondan/git-provenance/commit/b0fe46b095edd6ff2bf9ba4a45a8bd78220a178a))

## 0.1.0 (2026-12-20)


### Features

* stamp commits with encrypted provenance notes ([#8](https://github.com/udondan/git-provenance/issues/8)) ([78227e2](https://github.com/udondan/git-provenance/commit/78227e29e3658f87311510c9739342eea8c04c6f))


### Dependencies

* **deps:** update rust crate base64 to v0.23.1 ([#11](https://github.com/udondan/git-provenance/issues/11)) ([e544d7f](https://github.com/udondan/git-provenance/commit/e544d7faa4990b0126fcaaa30c21ff68e95026a1))
