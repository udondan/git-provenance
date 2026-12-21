# Security

## Reporting a vulnerability

Please report vulnerabilities privately through
[GitHub security advisories](https://github.com/udondan/git-provenance/security/advisories/new),
not in a public issue.

## Scope

`git-provenance` writes encrypted stamps into git notes, which are pushed to
the remote and can be public. Relevant issues are:

- a stamp that can be read without the key (with the encryption `none`, stamps
  are readable by design),
- a stamp that contains secrets, such as process arguments, tokens or
  environment variables other than the documented ones,
- a private key (`x25519`, `pq`) leaving the machine it was created on, or any
  key being written with permissions that let other users read it,
- a hook that blocks or breaks a commit or a push.

The obfuscation layer around the encryption only hides the format of a stamp.
It is not meant to protect the content, so a way to undo it without the
key is not a vulnerability.
