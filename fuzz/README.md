# Fuzz targets

Targets for `cargo-fuzz`:

- `open_archive` - arbitrary bytes through the full archive reader.
- `manifest` - arbitrary UTF-8 through the strict manifest parser.

They require a nightly toolchain and `cargo-fuzz`, which were not available in
the v0.1.0 development environment, so **no fuzzing run is claimed**. The
regular test suite uses property tests (`crates/zmd-core/tests/property.rs`) and
handcrafted hostile ZIPs (`crates/zmd-core/tests/security.rs`) instead.

To run later:

```sh
cargo install cargo-fuzz
cargo +nightly fuzz run open_archive
cargo +nightly fuzz run manifest
```
