# Platform support

Linux is the primary development and verification platform. The other targets
below were **compile-checked only** in this environment.

| Target | Build | Runtime tests | Notes |
| --- | --- | --- | --- |
| `x86_64-unknown-linux-gnu` | yes | yes | Full test suite, interop script, C ABI test, benchmarks. |
| `x86_64-pc-windows-msvc` | native CI build | CI `cargo test` on `windows-latest` | Path semantics, FFI tests and `NamedTempFile` rename behaviour run in CI. No emulator/GUI integration test. |
| `x86_64-pc-windows-gnu` | `cargo check --workspace --all-targets` | no | Cross-check only; the CI runtime job uses the MSVC host toolchain. |
| `x86_64-apple-darwin` | `cargo check --workspace --all-targets` | no | No macOS runtime available. Case-insensitive filesystem behaviour unverified. |
| `aarch64-linux-android` | `cargo check --workspace --all-targets` | no | No Android NDK link, device or emulator test. File-descriptor based entry access is designed for this use but unverified. |
| `i686-unknown-linux-gnu` | `cargo check --workspace --all-targets` | no | 32-bit `usize` conversion paths compile; no 32-bit runtime test (no multilib environment). |

Commands used:

```sh
rustup target add x86_64-pc-windows-gnu x86_64-apple-darwin aarch64-linux-android i686-unknown-linux-gnu
cargo check --workspace --all-targets --target <target>
```

Cross-compilation success is **not** evidence of runtime correctness. The
Windows row additionally has CI runtime tests (`cargo test --workspace
--all-targets` on `windows-latest`); macOS and Android do not. The
untested aspects are listed in [`known-limitations.md`](known-limitations.md)
and are treated as BLOCKED_ENVIRONMENT, not as passed acceptance criteria.

## MSRV

The workspace declares `rust-version = "1.88"` and `cargo +1.88 check
--workspace --all-targets` succeeds with the locked dependency set. The primary
build and test toolchain was Rust 1.100.1. The 1.88 floor comes from current
dependency versions (dev-dependencies included); `Cargo.lock` is the reference
resolution.
