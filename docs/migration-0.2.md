# Migrating to 0.2.0

`0.2.0` separates the normal `zmd-core` Rust API from the `zip` crate. ZMD
archives and the C ABI are unchanged, so no data migration is needed.

## Summary

| 0.1.x | 0.2.0 | Action |
| --- | --- | --- |
| `WriteOptions::timestamp: Option<zip::DateTime>` | `Option<zmd_core::Timestamp>` | Construct with `Timestamp::new(..)` or `Timestamp::default()`. |
| `ZmdError::Zip(zip::result::ZipError)` | `ZmdError::Zip(zmd_core::ZipError)` | Match on `ZipError` variants instead of `zip`'s. |
| `impl From<zip::result::ZipError> for ZmdError` | removed | Convert explicitly (see below). |
| `ZmdArchive::into_zip()` | behind the non-default `raw-zip` feature | Enable `raw-zip` or use the ZMD accessors. |

`ZmdError` is `#[non_exhaustive]`, so matches that end in `_ => ...` keep
compiling. Code that names the payload type needs the small changes below.

## Timestamps

Before:

```rust
use zip::DateTime;
let options = WriteOptions {
    timestamp: Some(DateTime::from_date_and_time(2024, 5, 1, 12, 0, 0).unwrap()),
    ..WriteOptions::default()
};
```

After:

```rust
use zmd_core::Timestamp;
let options = WriteOptions {
    timestamp: Some(Timestamp::new(2024, 5, 1, 12, 0, 0).expect("valid timestamp")),
    ..WriteOptions::default()
};
```

`Timestamp` is a local wall-clock ZIP/DOS timestamp with two-second resolution
and no timezone, in the range 1980-01-01 through 2107-12-31. `new` returns
`None` instead of silently rounding: odd seconds and 59/60 are not
representable. `Timestamp::default()` is the DOS epoch (1980-01-01 00:00:00),
which keeps archives reproducible.

## Errors

Before:

```rust
match err {
    ZmdError::Zip(zip::result::ZipError::FileNotFound) => ...,
    ZmdError::Zip(zip::result::ZipError::InvalidArchive(msg)) => ...,
    _ => ...,
}
```

After:

```rust
use zmd_core::ZipError;

match err {
    ZmdError::Zip(ZipError::FileNotFound) => ...,
    ZmdError::Zip(ZipError::InvalidArchive(msg)) => ...,
    _ => ...,
}
```

`ZipError` keeps the structured classification and the same message text:
`Io`, `InvalidArchive`, `UnsupportedArchive`, `FileNotFound`,
`InvalidPassword`, `CompressionMethodNotSupported`,
`DecompressedSizeLimitExceeded`, `DecompressedSizeUnknown`, plus `Other` for
future backend variants. `ZipError::Io` keeps the underlying `std::io::Error`
and is returned by `source()`.

If you converted a backend error directly:

```rust
// Before: let zmd: ZmdError = zip_error.into();
// After: convert through your own boundary, or enable `raw-zip` and handle it
// at the zip API. zmd-core no longer implements From<zip::result::ZipError>.
```

## Raw ZIP access

`ZmdArchive::into_zip()` still exists, but only with the non-default feature:

```toml
zmd-core = { version = "0.2", features = ["raw-zip"] }
```

It is an extension API: it exposes a `zip` type and is **not** covered by the
compatibility guarantees. The supported way to read entry data is
`open_entry`, `read_at`, `read_range` or `stored_span`; for an archive's
metadata use `probe`, `manifest`, `entries` and `audit`.

## Compatibility policy

- The default feature set of `zmd-core` does not expose `zip` types.
- `raw-zip` is opt-in and may change or disappear with any `zip` update.
- ZMD archive format, the C ABI and the semantics of the ZMD APIs are
  unchanged by this release.
