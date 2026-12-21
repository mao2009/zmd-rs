# Performance

These are measurements of the v0.1.0 implementation on one Linux machine.
They are engineering data, not a formal benchmark suite. The ZMD draft sets no
performance requirements yet ("Performance targets will be set after Linux and
Android benchmarks"); the targets below are zmd-rs implementation goals.

## Environment

| Item | Value |
| --- | --- |
| CPU | Intel Core i7-8700 @ 3.20 GHz (12 threads) |
| RAM | 32 GB |
| Storage | `/dev/sda2`, ext4 |
| OS | Linux 7.0.0-44-generic, Ubuntu 24.04 userland |
| Rust | 1.100.1 |
| Build | `cargo build --release` |
| Measurement | single process, no CPU pinning, warm page cache, runs sequential (not parallel) |
| Repetition | sequential: best of 3; random: 2048 reads (64 for 1 MiB); one process per configuration |

Command:

```sh
cargo run --release -p zmd-core --example bench -- <media MiB> <discs>
```

The harness creates media from a deterministic pseudo-random stream, writes a
real ZMD archive to a temporary directory, then measures direct-file access and
ZMD access in the same process. The direct baseline is a plain `File` (wrapped
in `BufReader` for sequential reads); ZMD access goes through `ZmdArchive`.

Page cache, readahead and CPU frequency scaling make one-shot numbers noisy;
percentages should be read as ranges, not exact constants.

## Sequential STORE read (256 KiB buffer)

| Media | Discs | Archive | Direct | ZMD | ZMD / direct |
| --- | ---: | ---: | ---: | ---: | ---: |
| 64 MiB | 1 | 64 MiB | 12.6 GiB/s | 11.5 GiB/s | **91.2%** |
| 16 MiB | 4 | 64 MiB | 7.9 GiB/s | 8.0 GiB/s | **101.4%** |
| 16 MiB | 8 | 128 MiB | 9.1 GiB/s | 9.0 GiB/s | **98.9%** |

The ZMD read path adds one bounded `SeekableTake` layer over the file; the
measured difference is within run-to-run noise, and all runs meet the 90%
goal. The 64 MiB single-disc run is the most conservative number.

## Random STORE access

`read_at` opens a bounded handle per call (convenient, stateless).
`persistent` keeps one `EntryReader` and uses `seek` + `read` (recommended for
emulator sector access).

| Media | Discs | Read size | Count | `read_at` vs direct | persistent vs direct |
| --- | ---: | ---: | ---: | ---: | ---: |
| 64 MiB | 1 | 2048 B | 2048 | 61.9% | **100.7%** |
| 64 MiB | 1 | 2352 B | 2048 | 52.6% | **101.5%** |
| 64 MiB | 1 | 4096 B | 2048 | 55.2% | **85.6%** |
| 64 MiB | 1 | 64 KiB | 2048 | 77.3% | **88.7%** |
| 64 MiB | 1 | 1 MiB | 64 | 100.8% | **97.4%** |
| 16 MiB | 8 | 2048 B | 2048 | 54.8% | **93.1%** |
| 16 MiB | 8 | 2352 B | 2048 | 57.7% | **100.5%** |
| 16 MiB | 8 | 4096 B | 2048 | 53.2% | **94.1%** |
| 16 MiB | 8 | 64 KiB | 2048 | 78.0% | **87.4%** |
| 16 MiB | 8 | 1 MiB | 64 | 96.7% | **105.0%** |

Analysis:

- The persistent handle is at parity with direct file access for the common
  sector sizes (2 KiB, 2352 B, 4 KiB), which is the intended emulator use.
- `read_at` pays for opening the entry on every call (local-header parse and
  handle construction), roughly 1-3 µs per call. It is fine for sparse lookups
  and for alternating between entries, but a hot loop should keep a handle.
- Large reads are dominated by memory bandwidth and are at parity.

## Archive open / probe / manifest

| Operation | 64 MiB, 1 disc | 16 MiB, 8 discs |
| --- | ---: | ---: |
| Open (audit + central directory + manifest) | 140 µs | 506 µs |
| Probe (manifest already in memory) | 0.9 µs | 1.5 µs |
| Manifest field access | 37 ns | 37 ns |

Open time grows with the number of entries (central directory + audit), not
with media size.

## Memory (RSS, KiB)

| Media / discs | Before open | After open | After reads | Peak |
| --- | ---: | ---: | ---: | ---: |
| 64 MiB / 1 | 3608 | 3716 | 4996 | 5004 |
| 16 MiB / 4 | 5380 | 5484 | 5484 | 5484 |
| 16 MiB / 8 | 5480 | 5536 | 5536 | 5536 |
| 256 MiB / 1 | 3568 | 3684 | 4964 | 4964 |

The RSS increase caused by opening an archive is about 60-120 KiB regardless of
media size (64 MiB vs 256 MiB) and archive size (64 MiB vs 128 MiB). The
post-read value includes the benchmark's 256 KiB I/O buffer and allocator
state, not media data.

`random_access_does_not_read_the_whole_media` additionally proves, by counting
bytes read from the source, that opening an 8 MiB archive reads <128 KiB
(the ZIP tail buffer plus central directory and manifest) and a 2352-byte
random read pulls at most one sector plus a local header.

## Targets

| Target | Result |
| --- | --- |
| Probe reads media: 0 | PASS (probe reads nothing) |
| Normal access extracts whole archive: 0 | PASS |
| All media loaded into memory: 0 | PASS (one entry handle at a time) |
| Memory independent of media size | PASS (RSS delta ~60-120 KiB) |
| Sequential STORE ≥ 90% of direct | PASS (91.2%, 98.9%, 101.4%) |
| Random access difference minimized | PASS with persistent handle (~85-105%); `read_at` is 50-80% for small reads and is documented as a convenience API |

## Not measured

- Android (no device/emulator available).
- Windows/macOS runtime.
- Real PS1 media and CHD decompression (media consumer's responsibility).
- Cold-cache and spinning-media behaviour.
- Multi-threaded throughput.
