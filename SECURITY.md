# Security policy

## Supported versions

| Version | Supported |
| --- | --- |
| 0.1.x | yes (development line) |

## Reporting a vulnerability

Please do not open a public issue for a security problem. Use GitHub's private
vulnerability reporting for <https://github.com/mao2009/zmd-rs> ("Report a
vulnerability" in the Security tab), or contact the maintainer listed in
`Cargo.toml`/the repository profile if private reporting is unavailable.

Include:

- affected version/commit,
- a minimal archive or input that reproduces the problem (synthetic data only;
  no copyrighted or personal data),
- the expected and observed behaviour,
- impact (memory, path escape, panic, data loss, ...),
- whether you intend to publish.

We aim to acknowledge reports within 7 days and to coordinate disclosure.

## What is a security issue here

- Extraction writing outside the destination, including via symlinks.
- Unsafe paths being accepted.
- Out-of-bounds reads, overlapping entry ranges, integer overflow.
- Excessive memory/CPU/disk use from a small archive (ZIP bomb).
- Panics or undefined behaviour at the FFI boundary.
- CRC/size checks silently bypassed.
- Archive content being executed or fetched implicitly.

CRC32 and SHA-256 are integrity checks, not authenticity: a forged archive with
matching digests is not a vulnerability of this library unless a documented
guarantee is broken.

## Security model

See [`docs/security.md`](docs/security.md) for the threat model, controls and
known gaps.
