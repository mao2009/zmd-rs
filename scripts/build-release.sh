#!/bin/sh
# Build v0.1.0 release artifacts into dist/ and write SHA256SUMS.
# Publication (tag, GitHub release, crates.io) is an Owner decision.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"

cargo build --workspace --release --locked

rm -rf dist
mkdir -p dist
cp target/release/zmdtool dist/
cp target/release/libzmd.so dist/ 2>/dev/null || true
cp target/release/libzmd.a dist/
cp crates/zmd-ffi/include/zmd.h dist/
cp LICENSE CHANGELOG.md dist/
cp docs/release-notes-0.1.0.md dist/
cp docs/specification-baseline.md dist/
cp Cargo.lock dist/Cargo.lock.txt

cd dist
sha256sum zmdtool libzmd.so libzmd.a zmd.h LICENSE CHANGELOG.md Cargo.lock.txt \
  > SHA256SUMS 2>/dev/null || \
sha256sum zmdtool libzmd.a zmd.h LICENSE CHANGELOG.md Cargo.lock.txt > SHA256SUMS
cat SHA256SUMS
