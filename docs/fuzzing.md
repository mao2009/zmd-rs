# Fuzzing

Targets live in `fuzz/` and use `cargo-fuzz` / libFuzzer.

Environment: nightly `1.103.0-nightly (47a8f579a 2026-12-20)`,
`cargo-fuzz 0.13.2`, Linux x86_64.

| Target | Areas covered | Runs | Duration | Corpus | Crashes |
| --- | --- | ---: | ---: | ---: | ---: |
| `open_archive` | archive open, ZIP audit, manifest, probe, validate, bounded random access, streaming read, extraction | 1,647,035 | 901 s | 181 files / 14 MiB | 0 |
| `manifest` | strict JSON, manifest model, limits | 24,532,642 | 901 s | 2,160 files / 8.6 MiB | 0 |
| `manifest_paths` | entry-name validation, reference resolution, collision detection | 7,146,804 | 901 s | 801 files / 3.2 MiB | 0 |

Command (one target shown; each ran to the 900 s limit):

```sh
cargo +nightly fuzz run open_archive /tmp/fuzz/corpus/open_archive -- \
  -max_total_time=900 -timeout=10 -rss_limit_mb=2048 \
  -artifact_prefix=/tmp/fuzz/artifacts/
```

Seeds: a valid synthetic ZMD archive, a valid manifest, and a small set of path
strings (`media/disc/disc.cue`, `../escape`, `C:/x`, `a\b`). Corpora were kept
outside the repository (`/tmp/fuzz`) to avoid committing generated data.

No crash, panic, OOM, hang or timeout was found, and `fuzz/artifacts/` is
empty, so no regression fixture was added. This is a bounded run, not a proof
of absence; the targets remain available for longer runs and CI.
