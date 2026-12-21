# C ABI (`libzmd`)

The C ABI is **experimental** in 0.1.0. It is intentionally small: version
information, archive open/close, probe/manifest/media/entry-name enumeration,
and bounded random access to STORE entries. It is designed for C/C++
emulators and frontends (including a future libretro VFS integration).

Header: `crates/zmd-ffi/include/zmd.h`
Example/test: `crates/zmd-ffi/tests/c_abi_test.c`

## Linking

The crate produces `cdylib`, `staticlib` and `rlib` artifacts named `zmd`:

```sh
cargo build -p zmd-ffi --release
# target/release/libzmd.so, libzmd.a
cc -I crates/zmd-ffi/include app.c target/release/libzmd.a -lpthread -ldl -lm
```

## API summary

| Function | Purpose |
| --- | --- |
| `zmd_version_string()` | Product version (borrowed). |
| `zmd_spec_version_string()` | Implemented ZMD specification version (borrowed). |
| `zmd_string_free(char *)` | Free an owned string. |
| `zmd_archive_open(path, &archive)` | Open and validate a ZMD archive. |
| `zmd_archive_close(archive)` | Release the archive. |
| `zmd_archive_manifest_json(archive)` | Manifest JSON (owned). |
| `zmd_archive_probe_json(archive)` | Probe JSON (owned). |
| `zmd_archive_entry_names_json(archive)` | Entry names as a JSON array (owned). |
| `zmd_archive_media_count(archive)` | Number of media objects. |
| `zmd_archive_media_json(archive, index)` | One media object as JSON (owned). |
| `zmd_entry_open(archive, name, &entry)` | Open a STORE entry for random access. |
| `zmd_entry_close(entry)` | Release the entry. |
| `zmd_entry_name(entry)` | Entry name (borrowed). |
| `zmd_entry_size(entry)` | Entry length. |
| `zmd_entry_read(entry, buf, len)` | Read; returns bytes, 0 at EOF, -1 on error. |
| `zmd_entry_seek(entry, offset, whence)` | Seek; returns new offset or -1. |
| `zmd_last_error_message()` | Thread-local message (borrowed). |
| `zmd_last_error_code()` | Thread-local status. |

## Ownership

- Archive handles come from `zmd_archive_open` and are released with
  `zmd_archive_close`.
- Entry handles come from `zmd_entry_open` and are released with
  `zmd_entry_close`. An entry handle owns its own file descriptor and remains
  valid after the archive is closed (so an emulator can close the archive and
  keep the inserted disc open).
- Owned `char *` strings must be passed to `zmd_string_free`.
- Borrowed strings (`zmd_version_string`, `zmd_spec_version_string`,
  `zmd_entry_name`, `zmd_last_error_message`) must not be freed and are valid
  until the owning handle is closed / the next error on that thread.

## Thread safety

Handles are not internally synchronized. One handle must not be used from two
threads simultaneously; different handles may be used concurrently. Error state
is thread-local.

## Error handling

Every function that can fail returns `zmd_status` or `-1`. Call
`zmd_last_error_message()` / `zmd_last_error_code()` immediately afterwards.
Rust panics are caught at the boundary and reported as `ZMD_ERR_PANIC`.

## Limits

The ABI uses the default `Limits`. A future version may add an options struct;
this is one reason the ABI is marked experimental.
