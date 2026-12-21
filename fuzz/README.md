# Fuzz targets

Targets for `cargo-fuzz` (six defined):

- `open_archive` - arbitrary bytes through the full archive reader.
- `manifest` - arbitrary UTF-8 through the strict manifest parser.
- `manifest_paths` - entry-name validation, reference resolution and collisions.
- `fuzz_entry_reader` - one entry handle with varied read/seek/error sequences.
- `fuzz_random_access` - STORE `read_at`/`read_range`/persistent/`DirectEntry`
  against the original media bytes.
- `fuzz_extraction_limits` - varied limits; bytes written must never exceed them.

Four targets were re-run for 15 minutes each in the v0.1.0 convergence round
(0 crashes); `manifest` and `manifest_paths` were unchanged and not re-run.
See [`../docs/fuzzing.md`](../docs/fuzzing.md). Bounded runs are not proof of
absence.

To run:

```sh
cargo install cargo-fuzz
cargo +nightly fuzz run open_archive
cargo +nightly fuzz run manifest
cargo +nightly fuzz run manifest_paths
cargo +nightly fuzz run fuzz_entry_reader
cargo +nightly fuzz run fuzz_random_access
cargo +nightly fuzz run fuzz_extraction_limits
```
