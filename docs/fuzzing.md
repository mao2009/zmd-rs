# Fuzzing

Targets live in `fuzz/` and use `cargo-fuzz` / libFuzzer.

Environment: nightly `1.103.0-nightly (47a8f579a 2026-12-20)`,
`cargo-fuzz 0.13.2`, Linux x86_64, ASan-instrumented release builds.

## Targets

| Target | What it actually exercises |
| --- | --- |
| `open_archive` | Archive open, ZIP audit, manifest parse/validation, probe, `read_at`, `read_range`, seekable and streaming entry reads, extraction to a sink |
| `manifest` | Strict JSON (duplicate keys, depth), manifest model and limits |
| `manifest_paths` | Entry-name validation, reference resolution, collision detection |
| `fuzz_entry_reader` | One entry handle driven through varying read sizes, zero-length reads, seeks, and post-error reads; asserts a failed reader never returns data/EOF again |
| `fuzz_random_access` | STORE `read_at`, `read_range`, persistent seek+read and `DirectEntry`, compared against the original media bytes; out-of-range seeks must fail |
| `fuzz_extraction_limits` | Varying entry/ratio/total/read-range limits; asserts bytes written never exceed the effective limit |

Fixtures for the last three targets are built with zmd-core itself
(`fuzz/fuzz_targets/fixture.rs`), so fuzz input drives operations on a valid
archive rather than only mutating the parser input.

## Runs (HEAD e4c68e9 + CR-07..CR-10 work)

| Target | Duration | Runs | Corpus (files / size) | Coverage (`cov` / `ft`) | Crashes | Timeouts | OOM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `open_archive` (re-run) | 901 s | 3,788,189 | 925 / 26 MiB | 2453 / 3646 | 0 | 0 | 0 |
| `fuzz_entry_reader` | 901 s | 49,123 | 346 / 1.4 MiB | 3436 / 4569 | 0 | 0 | 0 |
| `fuzz_random_access` | 901 s | 48,921 | 194 / 796 KiB | 3399 / 4092 | 0 | 0 | 0 |
| `fuzz_extraction_limits` | 901 s | 24,804 | 153 / 624 KiB | 3467 / 3804 | 0 | 0 | 0 |

`manifest` and `manifest_paths` were not re-run this round because their code
paths were unchanged (previous runs: 24,532,642 and 7,146,804 runs, 0 crashes).
Coverage values are libFuzzer's counters after loading the corpus
(`-runs=0`), comparable within a target but not across builds.

Command:

```sh
cargo +nightly fuzz run <target> /tmp/fuzz/corpus/<target> -- \
  -max_total_time=900 -timeout=10 -rss_limit_mb=2048 \
  -artifact_prefix=/tmp/fuzz/artifacts/
```

Corpora are kept outside the repository. No crash, panic, OOM, hang or timeout
was found in these runs, and the artifact directory is empty, so no new
regression fixture was needed. An earlier short run of
`fuzz_extraction_limits` found an assertion bug in the *target* (it assumed
`read_range` used the per-operation limits); the target was corrected to open a
second archive with those limits, and no library defect was involved.

### v0.1.1 dependency update

After upgrading `zip` to 9.7.3, all six registered targets were run bounded
(2,000 runs each, `-max_total_time=25`): `open_archive`, `manifest`,
`manifest_paths`, `fuzz_entry_reader`, `fuzz_random_access` and
`fuzz_extraction_limits`. 0 crashes, 0 timeouts, 0 OOM. `fixture.rs` is a
shared helper, not a registered `[[bin]]` target. These short runs are a smoke
check for the dependency change, not a replacement for the 15-minute runs
above.

This is bounded evidence, not a proof of absence.
