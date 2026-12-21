# Examples

Runnable Rust examples live next to the library that they demonstrate:

```sh
cargo run -p zmd-core --example bench
cargo run -p zmd-core --example opendumper
```

The C ABI example/test is `crates/zmd-ffi/tests/c_abi_test.c` and is built by
`scripts/test-c-abi.sh`.
