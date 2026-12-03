# Security policy

## Supported versions

Fixes land on `main` and in the latest release. YangForge is pre-1.0, so
older releases do not get backports.

| Version | Supported |
| --- | --- |
| 0.1.x | Yes |
| older | No |

## Report a vulnerability

Report it privately through
[GitHub's vulnerability reporting](https://github.com/chiranjeevi-max/yangforge/security/advisories/new).
Do not open a public issue.

Include the version or commit, the input or request that triggers the
problem, and what an attacker gains. You should get an acknowledgement
within 7 days. Once a fix is released, the advisory is published with credit
to the reporter unless you ask otherwise.

## Threat model

YangForge is a local tool. The server is built to be reached only from the
same machine:

- It binds `127.0.0.1` by default, and the Compose file publishes the port on
  loopback only.
- It accepts only loopback `Host` values, refuses cross-site requests and
  non-loopback origins, and sends no CORS headers.
- File loads resolve inside `fixtures/` or an explicit `--allow-path`. Path
  traversal and symlink escapes are refused.
- YANG text, snapshots, and request bodies are treated as untrusted. Every
  input has a size or depth bound, listed in
  [ARCHITECTURE.md](ARCHITECTURE.md#11-numeric-limits).

In scope: anything that breaks those boundaries. That includes a file read
outside the allowed paths, a request from another origin that the server
accepts, or an input that crashes the server or exhausts memory despite the
limits.

Out of scope: running the server on a non-loopback address with `--bind`.
That setup has no authentication, and the README does not support it.
