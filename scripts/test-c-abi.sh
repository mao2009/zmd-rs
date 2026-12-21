#!/bin/sh
# Build and run the C ABI smoke test.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
archive=${1:?usage: test-c-abi.sh <archive.zmd> <entry-name>}
entry=${2:?usage: test-c-abi.sh <archive.zmd> <entry-name>}
cargo build -p zmd-ffi --release
cc -std=c11 -Wall -Wextra -Werror -O2 \
  -I "$root/crates/zmd-ffi/include" \
  "$root/crates/zmd-ffi/tests/c_abi_test.c" \
  "$root/target/release/libzmd.a" \
  -lpthread -ldl -lm -o "$root/target/c_abi_test"
"$root/target/c_abi_test" "$archive" "$entry"
