# Specification baseline

| Item | Value |
| --- | --- |
| Specification | ZMD - ZIP Multi Disc |
| Specification version | `0.1.0-draft` (status: experimental, not ratified) |
| Repository | <https://github.com/mao2009/zmd-spec> |
| Commit | `ed669be41c0a029be0ad73a1d1be49ab763722c1` |
| Commit date | 2026-12-21 (per upstream commit) |
| Authoritative text | `spec/en/specification.md` (English) |
| Informative translation | `spec/ja/specification.md` (Japanese) |
| Product version | `0.2.0` |

The English specification states that it is authoritative and that
translations are informative. Any disagreement between this implementation and
the Japanese text is resolved in favour of the English text.

## Version distinction

- **Product version `0.2.0`** is the version of the zmd-rs crates and
  `zmdtool`.
- **Specification version `0.1.0-draft`** is the version of the ZMD draft that
  this product implements.

A 0.1.0 product release does **not** mean that the ZMD specification has been
ratified. zmd-rs makes no claim of conformance to a final ZMD 1.0.

## Implementation policy for ambiguous references

The draft's example uses archive-root-relative companion names while §5 says
companions resolve relative to the referring file. zmd-rs accepts both: an
exact root-relative name wins; otherwise the reference is resolved against the
directory of the referring entry and must stay inside the archive. This
precedence is an implementation policy pending zmd-spec issue #4.

## How the baseline is used

- Every MUST/MUST NOT/SHOULD/MAY in the English text is tracked in
  [`conformance.md`](conformance.md).
- Where the draft is silent or explicitly says a detail "remains open", the
  behaviour is recorded as an implementation policy, not as a specification
  requirement (see [`architecture.md`](architecture.md) and
  [`known-limitations.md`](known-limitations.md)).
- The draft is not modified by this repository. Feedback is filed against
  zmd-spec (see [`spec-feedback.md`](spec-feedback.md)).
