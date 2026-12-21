# Fuzz targets

Targets for `cargo-fuzz`:

- `open_archive` - arbitrary bytes through the full archive reader.
- `manifest` - arbitrary UTF-8 through the strict manifest parser.
- `manifest_paths` - entry-name validation, reference resolution and collision
  detection.

Three 15-minute runs with 0 crashes are recorded in
[`../docs/fuzzing.md`](../docs/fuzzing.md). That is bounded evidence, not proof
of absence.

To run:

```sh
cargo install cargo-fuzz
cargo +nightly fuzz run open_archive
cargo +nightly fuzz run manifest
cargo +nightly fuzz run manifest_paths
```
