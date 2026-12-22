# zmd-rs

**ZMD (ZIP Multi Disc) reference implementation in Rust - _One Game, One File._**

`zmd-rs` implements the [ZMD specification draft](https://github.com/mao2009/zmd-spec):
an open ZIP/ZIP64-based archive for game media, metadata, manuals, images and
related documents. It preserves existing media formats (CHD, BIN/CUE, ISO,
ROM, ...) without conversion and provides bounded random access to stored
media without extracting the archive.

> **Status:** product version **0.1.1** (security release). This implements the ZMD draft
> **0.1.0-draft** (zmd-spec commit
> `ed669be41c0a029be0ad73a1d1be49ab763722c1`). It is **not** a claim of
> conformance to a ratified ZMD 1.0.

## Workspace

| Crate | Purpose |
| --- | --- |
| `zmd-core` | Manifest model, reader, writer, editor, validation, secure extraction, verification |
| `zmd-cli` | `zmdtool` command line interface |
| `zmd-ffi` | Experimental C ABI (`libzmd`) for emulators and frontends |

## Features

- ZIP and ZIP64 reading/writing, including archives and entries larger than 4 GiB.
- Manifest with required fields, provisional optional fields, unknown-field preservation.
- Media and companion entries stored uncompressed; other entries may use DEFLATE.
- Bounded `Read + Seek` random access to STORE entries; reads never cross entry boundaries.
- Memory use independent of media size: only the central directory and manifest are held.
- Secure extraction (path traversal, symlink parents, collisions, overwrite control).
- Structural ZIP audit: duplicate names, local/central header consistency, overlapping ranges, encryption, split archives, special files.
- Configurable resource limits, strict JSON parsing (duplicate keys, nesting depth).
- CRC32 and SHA-256 verification.
- Atomic archive creation and editing (temporary file + rename).
- `zmdtool` with human and `--json` output.
- Experimental C ABI with an opaque-handle design and a C test.

## Build

Requires Rust 1.88 or newer. Linux is the primary development platform.

```sh
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## CLI

```sh
# Create
zmdtool create game.zmd --manifest manifest.json \
  --file media/disc1.chd=disc1.chd \
  --file media/disc2/disc.cue=disc2/disc.cue \
  --file media/disc2/disc.bin=disc2/disc.bin

# Inspect
zmdtool probe game.zmd
zmdtool probe game.zmd --json
zmdtool info game.zmd
zmdtool list game.zmd

# Check and verify (CRC32 + SHA-256)
zmdtool validate game.zmd
zmdtool verify game.zmd --json

# Extract (safe, no overwrite by default)
zmdtool extract game.zmd out/

# Edit (rebuild + atomic replace)
zmdtool add game.zmd --manifest manifest2.json --file docs/guide.pdf=guide.pdf
zmdtool update game.zmd --title en="New Title" --platform ps1
zmdtool remove game.zmd docs/guide.pdf --manifest manifest3.json
```

Exit codes: `0` success, `1` I/O/usage, `2` invalid ZMD, `3` integrity failure,
`4` refused for safety.

## Library

```rust
use zmd_core::ZmdArchive;

fn main() -> zmd_core::Result<()> {
    let mut archive = ZmdArchive::open("game.zmd")?;
    let probe = archive.probe();
    println!("{} ({} media)", probe.title, probe.media_count);

    // Random access: reads exactly one 2352-byte sector.
    let mut sector = [0u8; 2352];
    let n = archive.read_at("media/disc1.bin", 2048 * 16, &mut sector)?;
    println!("read {n} bytes");
    Ok(())
}
```

See `docs/api.md` for the full API guide.

## C ABI

Headers are in `crates/zmd-ffi/include/zmd.h`; the test is
`crates/zmd-ffi/tests/c_abi_test.c`.

```sh
cargo build -p zmd-ffi --release
cc -I crates/zmd-ffi/include crates/zmd-ffi/tests/c_abi_test.c \
   target/release/libzmd.a -lpthread -ldl -lm -o c_abi_test
./c_abi_test game.zmd media/disc1.bin
```

The ABI is experimental in the 0.1.x series. See `docs/ffi.md`.

## Platform support

| Target | Status |
| --- | --- |
| Linux x86_64 | built, tested, benchmarked |
| Windows x86_64 | `cargo check` + CI runtime tests on `windows-latest` (no emulator/GUI test) |
| macOS x86_64 | `cargo check` only (no runtime test) |
| Android arm64 | `cargo check` only (no NDK link, device or emulator test) |

Cross-compilation success is not the same as runtime verification. See
`docs/platforms.md`.

## Specification baseline

- Specification: ZMD `0.1.0-draft` (English text authoritative)
- zmd-spec commit: `ed669be41c0a029be0ad73a1d1be49ab763722c1`
- Product version: `0.1.1`

Conformance status is tracked in `docs/conformance.md`.

## Known limitations

- The ZMD manifest JSON Schema, media/platform registries, digest storage and
  extension negotiation are not defined by the draft. zmd-rs validates what
  the draft defines and keeps everything else as preserved optional data.
- Non-seekable input is not accepted for direct access (the draft puts it
  outside the direct-access guarantee).
- Android and Windows/macOS runtime behaviour is unverified.
- The C ABI is experimental.

See `docs/known-limitations.md`.

## License

MIT. See [LICENSE](LICENSE).
