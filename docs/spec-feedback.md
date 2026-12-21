# Feedback filed against zmd-spec

Baseline: ZMD `0.1.0-draft`, commit
`ed669be41c0a029be0ad73a1d1be49ab763722c1`.

These issues were found while implementing zmd-rs. They are proposals; the
specification was **not** changed by this repository and the Owner has not
ratified any of them.

| Issue | Title | Priority | v0.1.0 impact |
| --- | --- | --- | --- |
| [#1](https://github.com/mao2009/zmd-spec/issues/1) | Define the official manifest JSON Schema and optional-field types | High | Internal validation only; no official schema claimed |
| [#2](https://github.com/mao2009/zmd-spec/issues/2) | Define SHA-256 digest storage and mismatch semantics | Medium | Digests computed/reported, not stored in the manifest |
| [#3](https://github.com/mao2009/zmd-spec/issues/3) | Make ZIP header consistency, duplicates and overlap rules normative | High | Audit implemented with documented policy |
| [#4](https://github.com/mao2009/zmd-spec/issues/4) | Clarify reference resolution: root-relative vs relative to the referring file | High | Both accepted, canonicalized to root-relative |
| [#5](https://github.com/mao2009/zmd-spec/issues/5) | Define required-extension negotiation and reader behaviour | Medium | Extensions preserved, not negotiated |
| [#6](https://github.com/mao2009/zmd-spec/issues/6) | Publish registries for platform, media type and media format identifiers | Medium | Identifiers treated as opaque strings |
| [#7](https://github.com/mao2009/zmd-spec/issues/7) | Define conformance profiles and testable role requirements | Medium | No formal profile claimed |
| [#8](https://github.com/mao2009/zmd-spec/issues/8) | Make entry-name normalization and case-folding policy normative | High | NFC + ASCII case fold detection; extraction strict |

Each issue contains the target section, the problem, reproduction conditions,
implementation and interoperability impact, a recommended resolution,
alternatives, priority and v0.1.0 impact.

## Owner decisions that would change zmd-rs behaviour

- Reference resolution precedence (#4).
- Whether normalization/case collisions are invalid archives or only invalid
  for extraction (#8).
- Required-extension rejection semantics (#5).
- Any official digest field (#2).

Until those are decided, zmd-rs records its behaviour as implementation policy
and does not present it as a specification requirement.
