# Performance

Measurements of the v0.1.0 implementation on one Linux machine after the
CR-01..CR-06 fixes. They are engineering data, not a formal benchmark suite.
The ZMD draft sets no performance requirements yet; the targets below are
zmd-rs implementation goals.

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

Commands:

```sh
cargo run --release -p zmd-core --example bench -- <media MiB> <discs>
cargo run --release -p zmd-ffi --example ffi_bench
```

Page cache, readahead and CPU frequency scaling make single-run numbers noisy;
percentages are ranges, not exact constants.

## Sequential STORE read (256 KiB buffer)

| Media | Discs | Archive | Direct | ZMD | ZMD / direct |
| --- | ---: | ---: | ---: | ---: | ---: |
| 64 MiB | 1 | 64 MiB | 11.8 GiB/s | 11.8 GiB/s | **100.2%** |
| 16 MiB | 4 | 64 MiB | 11.6 GiB/s | 11.7 GiB/s | **100.7%** |
| 16 MiB | 8 | 128 MiB | 11.3 GiB/s | 12.2 GiB/s | **107.4%** |
| 256 MiB | 1 | 256 MiB | 10.8 GiB/s | 10.5 GiB/s | **96.4%** |

All runs are above the 90% goal. Before the fixes (same harness, earlier runs)
the same configurations measured 91.2%, 101.4% and 98.9%; the differences are
within run-to-run noise, so no sequential regression is observed. The
additional per-read size checks are integer comparisons.

## Random STORE access

`read_at` opens a bounded handle per call (stateless convenience).
`persistent` keeps one `EntryReader` and uses `seek` + `read` (recommended for
emulator sector access).

| Media | Discs | Read size | Count | `read_at` vs direct | persistent vs direct |
| --- | ---: | ---: | ---: | ---: | ---: |
| 64 MiB | 1 | 2048 B | 2048 | 51.1% | **86.4%** |
| 64 MiB | 1 | 2352 B | 2048 | 54.0% | **91.9%** |
| 64 MiB | 1 | 4096 B | 2048 | 62.0% | **96.6%** |
| 64 MiB | 1 | 64 KiB | 2048 | 73.9% | **94.5%** |
| 64 MiB | 1 | 1 MiB | 64 | 105.5% | **109.9%** |
| 16 MiB | 8 | 2048 B | 2048 | 84.1% | **159.6%** |
| 16 MiB | 8 | 2352 B | 2048 | 51.6% | **92.8%** |
| 16 MiB | 8 | 4096 B | 2048 | 64.7% | **102.3%** |
| 16 MiB | 8 | 64 KiB | 2048 | 87.6% | **115.2%** |
| 16 MiB | 8 | 1 MiB | 64 | 82.3% | **84.9%** |
| 256 MiB | 1 | 2352 B | 2048 | 50.3% | **86.1%** |
| 256 MiB | 1 | 4096 B | 2048 | 47.6% | **76.7%** |

Analysis:

- The persistent handle is at parity with direct file access for common
  sector sizes; the spread is dominated by page-cache and scheduler noise.
- `read_at` pays for opening the entry on every call. It is intended for sparse
  lookups and alternating between entries, not hot loops.
- Large reads are memory-bandwidth bound.
- No consistent regression versus the pre-fix measurements (persistent values
  were 85.6-105.0% before; now 76.7-159.6%). The spread is dominated by
  page-cache and scheduler noise, so the two runs are not directly comparable
  per cell.

## C ABI entry path after CR-04

`ffi_bench` performs 100,000 random 2352-byte reads through
`zmd_entry_seek` + `zmd_entry_read` and compares them with `seek` + `read` on a
plain file descriptor:

| Run | C ABI (positioned I/O) | Direct seek+read | Direct / C ABI |
| --- | ---: | ---: | ---: |
| 1 | 116.9 ms | 182.5 ms | 156.1% |
| 2 | 122.6 ms | 170.5 ms | 139.0% |

Positioned I/O (`pread`/`seek_read`) avoids a separate seek syscall per read, so
CR-04 does not introduce a performance regression in the measured path.

## Archive open / probe / manifest

| Operation | 64 MiB, 1 disc | 16 MiB, 8 discs |
| --- | ---: | ---: |
| Open (audit + central directory + manifest) | 130 µs | 477 µs |
| Probe (manifest already in memory) | 1.0 µs | 1.4 µs |
| Manifest field access | 35 ns | 36 ns |

Open time grows with the number of entries, not media size.

## Memory (RSS, KiB)

| Media / discs | Before open | After open | After reads | Peak |
| --- | ---: | ---: | ---: | ---: |
| 64 MiB / 1 | 3628 | 3680 | 4960 | 4960 |
| 16 MiB / 4 | 5392 | 5464 | 5464 | 5464 |
| 16 MiB / 8 | 5324 | 5460 | 5460 | 5460 |
| 256 MiB / 1 | 3688 | 3744 | 5024 | 5024 |

The RSS increase caused by opening an archive is about 52-136 KiB regardless of
media size (64 MiB vs 256 MiB) and archive size (64 MiB vs 128 MiB). The
post-read value includes the benchmark's 256 KiB I/O buffer and allocator state,
not media data.

Deterministic checks:

- `random_access_does_not_read_the_whole_media`: opening an 8 MiB archive reads
  <128 KiB (ZIP tail buffer plus central directory and manifest); a 2352-byte
  random read pulls at most one sector plus a local header; probe reads nothing.
- `huge_read_range_is_rejected_without_huge_allocation`: a tracking allocator
  proves that `read_range(..., usize::MAX)` allocates less than 1 MiB before
  returning `LimitExceeded`.

## Targets

| Target | Result |
| --- | --- |
| Probe reads media: 0 | PASS (probe reads nothing) |
| Normal access extracts whole archive: 0 | PASS |
| All media loaded into memory: 0 | PASS (one entry handle at a time) |
| Memory independent of media size | PASS (RSS delta ~52-136 KiB) |
| Sequential STORE ≥ 90% of direct | PASS (96.4-107.4%) |
| Random access difference minimized | PASS with persistent handle; `read_at` is documented as a convenience API |
| No CR-04 regression | PASS (C ABI 1.39-1.56x the baseline throughput, i.e. 64-72% of its time) |

## Not measured

- Android, Windows and macOS runtime.
- Real PS1 media and CHD decompression (media consumer's responsibility).
- Cold-cache and spinning-media behaviour.
- Multi-threaded throughput.

## 5-run medians after CR-07..CR-10

The harness now repeats each measurement five times and reports median with
min/max. Two representative configurations were re-run on the same machine
(warm page cache, exclusive):

64 MiB x 1 disc:

| Measurement | Median | Min..max | vs direct (median) |
| --- | ---: | ---: | ---: |
| Sequential direct | 4.886 ms | 4.726..5.909 ms | - |
| Sequential ZMD | 5.191 ms | 5.126..5.425 ms | **94.1%** |
| 2048 B random direct | 3.044 ms | 3.023..3.219 ms | - |
| 2048 B `read_at` | 5.598 ms | 5.405..5.919 ms | 54.4% |
| 2048 B persistent | 3.054 ms | 3.022..3.200 ms | **99.7%** |
| 2352 B persistent | 3.309 ms | 3.187..3.360 ms | **90.9%** |
| 4096 B persistent | 3.589 ms | 3.384..3.964 ms | **92.9%** |
| 64 KiB persistent | 12.995 ms | 12.863..13.171 ms | **94.8%** |
| 1 MiB persistent | 5.154 ms | 5.003..5.365 ms | **98.8%** |

16 MiB x 8 discs:

| Measurement | Median | Min..max | vs direct (median) |
| --- | ---: | ---: | ---: |
| Sequential direct | 1.395 ms | 1.202..1.485 ms | - |
| Sequential ZMD | 1.378 ms | 1.268..1.856 ms | **101.3%** |
| 2048 B persistent | 2.987 ms | 2.914..3.056 ms | **100.3%** |
| 2352 B persistent | 3.087 ms | 3.062..3.528 ms | **98.4%** |
| 4096 B persistent | 3.325 ms | 3.259..3.628 ms | **100.3%** |
| 64 KiB persistent | 11.287 ms | 10.997..11.815 ms | **96.5%** |
| 1 MiB persistent | 4.486 ms | 4.114..4.682 ms | **106.9%** |

Archive open/probe at this HEAD: 127 µs / 0.8 µs (64 MiB, 1 disc) and
407 µs / 1.0 µs (16 MiB, 8 discs). RSS increase after open: +68 KiB and
+64 KiB respectively, independent of media size.

Comparison with the `e4c68e9` baseline (previous table): sequential remains
above 90% in every run, persistent random access remains at parity within the
observed noise (the spread is dominated by page cache and scheduler effects),
and no memory growth proportional to media size appears. The `read_at`
convenience API is still slower for small reads because it opens a handle per
call; the persistent-handle path is the supported high-performance path.

## v0.1.1 dependency update (`zip` 9.7.3)

The v0.1.1 security release replaces `zip` 2.6.1 with 9.7.3. The same harness
and machine were used for both builds (64 MiB x 2 discs, warm page cache,
three runs per build, median per run):

| Measurement | v0.1.0 (`zip` 2.6.1) | v0.1.1 (`zip` 9.7.3) |
| --- | ---: | ---: |
| Archive open | 150-211 µs | 129-141 µs |
| Sequential ZMD read (64 MiB) | 4.48-4.60 ms | 4.45-4.58 ms |
| 2048 B persistent handle | 2.61-2.63 ms | 2.61-2.66 ms |
| 1 MiB persistent handle | 4.17-4.21 ms | 4.05-4.18 ms |

Ranges are run-to-run spread. Every difference is inside that spread, so no
performance regression is attributed to the upgrade; the STORE random-access
and persistent-handle paths are at parity. RSS after the reads was 4964 KiB
(v0.1.0) and 4644-4760 KiB (v0.1.1): no media-proportional growth, and the
slightly smaller footprint follows from narrowing the DEFLATE feature (no
zopfli).
