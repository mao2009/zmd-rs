# Test fixtures

No copyrighted media, BIOS dumps, manuals or personal data are stored here.
Tests generate synthetic fixtures at run time (deterministic pseudo-random
bytes, handcrafted ZIP structures, temporary directories).

If a binary fixture becomes necessary, it must be synthetic, documented and
small.

## `zmd-v0.1.0-multidisc.zmd.hex`

Compatibility fixture: a ZMD archive written by `zmdtool` 0.1.0 (product
version 0.1.0, `zip` 2.6.1, commit `dcd717f`). The current reader must keep
reading it after dependency upgrades.

- Content: 2 media (`media/disc1.bin` + `media/disc1.cue`, `media/disc2.bin`),
  one document (`docs/manual.txt`) and `manifest.json`, game platform `3do`,
  titles `Compat Game` / `互換ゲーム`.
- Payloads are synthetic: byte `i` is `(i * 37 + 11) % 251`.
- Size: 7,558 decoded bytes, stored as lowercase hex (64 characters per
  line) so the change budget stays line-measurable. SHA-256 of the decoded
  archive:
  `b8ca664d61957606e5a144286c8e513492da44b4651e6d66c56e25e6532cdfdc`.

It is used by `crates/zmd-core/tests/core.rs::reads_archive_written_by_v0_1_0`.
