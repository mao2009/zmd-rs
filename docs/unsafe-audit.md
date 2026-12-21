# unsafe audit (zmd-ffi)

Generated occurrence table: `python3 scripts/unsafe-audit.py` at this HEAD.
`zmd-core`'s library target is `#![forbid(unsafe_code)]`; every `unsafe`
occurrence in the `zmd-ffi` library target is catalogued here. Two other
targets also contain `unsafe` and are **not** covered by the Miri run:
`crates/zmd-core/tests/allocation.rs` (a test-only `GlobalAlloc` forwarding
wrapper) and `crates/zmd-ffi/examples/ffi_bench.rs` (benchmark calls to the C
ABI).

## Miri result

- Initial full run: **92 memory-leak reports** in the saved log (the review summary
  said 89; the count varies with which tests panic and how Miri schedules
  short reads). Plus 2 non-leak error lines (abort summary / test failed).
- Independent root causes: **1**.
- Implementation defects: **0**.
- Test defects: **3 tests** (`entry_handles_have_independent_cursors`,
  `relative_path_open_is_independent_of_cwd`,
  `entry_survives_archive_close_and_path_replacement`) assumed that
  `zmd_entry_read` always fills the buffer. A short read is legal, and Miri's
  `pread` sometimes returns a short read; the assertion panicked before the C
  handles were closed, so Miri reported the still-live handles as leaks.
- Environment constraints: **0**. The short read is allowed by the `Read`
  contract and by `read_at`; it is not a Miri unsupported operation.
- Fix: a `read_exact_c` test helper loops on short reads; five additional
  open/close/read/seek/two-entry tests were added. No leak checker was disabled
  and no test was removed.
- Re-run: `MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri test -p zmd-ffi
  -- --test-threads=1` -> **10 passed, 0 failed, 0 leaked, 337 s**.
- Unresolved: **0**.

Miri is evidence against UB in the exercised paths, not a proof for the whole
C ABI. Miri runs on the Linux host, so `#[cfg(windows)]` code (the cursor lock
and `seek_read`) and the non-Unix fallback are not interpreted by Miri; Windows
correctness there rests on the `windows-latest` CI tests.

## Category judgement

| Kind | Occurrences | Necessity | Preconditions / caller responsibility | Implementation validation | SAFETY comment | Regression test | Judgement |
| --- | ---: | --- | --- | --- | --- | --- | --- |
| E | 14 | Required: C ABI entry points take raw pointers | Valid live handles, NUL-terminated strings, writable out slots | NULL checks, UTF-8 checks, `len <= isize::MAX`; liveness cannot be validated | `# Safety` on every function | C ABI test, FFI unit tests | Required |
| H | 6 | Dereference of opaque handles | Handle from the matching open function, live for the call | NULL checked; liveness/lifetime is the caller's contract | Yes (function contract) | FFI unit tests | Required |
| N | 2 | Borrow a C string | NUL-terminated, valid for the call | UTF-8 validated; length not trusted beyond NUL | Yes | C ABI test | Required |
| O | 2 | Write an out parameter | Non-NULL, aligned, writable pointer | NULL checked before write | Yes | C ABI test | Required |
| P | 2 | Transfer ownership to C | Caller must free with the matching close | No double transfer in the code path | Yes | C ABI test, close-order tests | Required |
| R | 3 | Reconstruct ownership | Pointer came from this API exactly once | No validation possible | Yes | C ABI test | Required |
| S | 1 | Caller buffer slice | Buffer valid for `len`; `len != 0` implies non-NULL | NULL/zero handled, `len > isize::MAX` rejected | Yes | C ABI boundary tests | Required |
| T | 30 | Test code calls the unsafe API | Tests pass valid pointers | N/A | N/A | These are the tests | Test-only |

## Audited properties

| Property | Result |
| --- | --- |
| NULL pointer handling | Every raw pointer argument is checked before use (`out`, archive, entry, name, path, buffer when `len != 0`). |
| `len` / `isize` conversion | `len > isize::MAX` is rejected; `read` returns `usize` then casts to `isize` only for accepted `len`. |
| Alignment | Buffers are byte buffers (`align = 1`); out pointers must be correctly aligned by the C caller and cannot be validated portably. |
| Ownership transfer | `Box::into_raw` is paired with `zmd_*_close`; documented in `zmd.h` and this crate. |
| Double free | Caller contract: close exactly once. Rust cannot validate it. |
| Entry lifetime after archive close | Supported by design: entry holds a duplicated descriptor; tested. |
| Same handle from two threads | Not allowed; documented. |
| Different handles in parallel | Allowed and tested (Rust threads); Windows positioned reads are serialized per archive. |
| `last_error` lifetime/thread safety | Thread-local; borrowed until the next call on that thread. |
| Panic across the FFI boundary | `catch_unwind` on entry points with fallible logic; simple accessors have no fallible logic. |
| Integer conversion at the boundary | Sizes/offsets are `u64`; seek is `i64` with validated ranges; negative `SEEK_SET` rejected. |
| Invalid arbitrary pointer from C | **Cannot** be validated by Rust. This is the caller's UB, as documented in the header. |

## AA-RS-008 (analysis incomplete)

The analyzer reported 24 incomplete-analysis warnings at the previous HEAD:
macro expansion (`json!`, `thread_local!`) and `#[cfg]`-gated items. They are
coverage warnings, not findings. Manual review of those sites: the `json!`
macros only construct `serde_json::Value`, `thread_local!` holds the error slot,
and the cfg branches are platform-specific I/O and Windows path checks. No
hidden crate dependency or unsafe block was found there. This is not proof of
absence, and the count is re-checked at the final HEAD in `docs/analyzers.md`.

## Occurrence table

| Line | Kind | Note |
| ---: | --- | --- |
| 256 | N | C string borrow |
| 324 | E | FFI entry declaration |
| 329 | R | ownership reconstruction |
| 340 | E | FFI entry declaration |
| 350 | O | out-parameter write |
| 410 | P | ownership transfer |
| 425 | E | FFI entry declaration |
| 430 | R | ownership reconstruction |
| 442 | H | opaque handle dereference |
| 450 | E | FFI entry declaration |
| 468 | E | FFI entry declaration |
| 483 | E | FFI entry declaration |
| 501 | E | FFI entry declaration |
| 517 | E | FFI entry declaration |
| 548 | E | FFI entry declaration |
| 559 | O | out-parameter write |
| 565 | H | opaque handle dereference |
| 566 | N | C string borrow |
| 614 | P | ownership transfer |
| 628 | E | FFI entry declaration |
| 633 | R | ownership reconstruction |
| 641 | E | FFI entry declaration |
| 647 | H | opaque handle dereference |
| 655 | E | FFI entry declaration |
| 661 | H | opaque handle dereference |
| 669 | E | FFI entry declaration |
| 690 | S | caller buffer slice |
| 692 | H | opaque handle dereference |
| 713 | E | FFI entry declaration |
| 739 | H | opaque handle dereference |
| 844 | T | test-only call with valid pointers |
| 852 | T | test-only call with valid pointers |
| 858 | T | test-only call with valid pointers |
| 869 | T | test-only call with valid pointers |
| 879 | T | test-only call with valid pointers |
| 901 | T | test-only call with valid pointers |
| 911 | T | test-only call with valid pointers |
| 912 | T | test-only call with valid pointers |
| 924 | T | test-only call with valid pointers |
| 925 | T | test-only call with valid pointers |
| 935 | T | test-only call with valid pointers |
| 937 | T | test-only call with valid pointers |
| 938 | T | test-only call with valid pointers |
| 958 | T | test-only call with valid pointers |
| 959 | T | test-only call with valid pointers |
| 960 | T | test-only call with valid pointers |
| 980 | T | test-only call with valid pointers |
| 982 | T | test-only call with valid pointers |
| 1001 | T | test-only call with valid pointers |
| 1008 | T | test-only call with valid pointers |
| 1009 | T | test-only call with valid pointers |
| 1010 | T | test-only call with valid pointers |
| 1022 | T | test-only call with valid pointers |
| 1023 | T | test-only call with valid pointers |
| 1024 | T | test-only call with valid pointers |
| 1055 | T | test-only call with valid pointers |
| 1062 | T | test-only call with valid pointers |
| 1063 | T | test-only call with valid pointers |
| 1087 | T | test-only call with valid pointers |
| 1088 | T | test-only call with valid pointers |
