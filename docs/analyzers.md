# Analyzer gates (analyzer-rs series)

The Owner's analyzer-rs tools were located, built and run against this
workspace. Contracts are committed so the gates are reproducible.

## Tools

| Tool | Repository | Commit installed | Version |
| --- | --- | --- | --- |
| `cargo-architecture` | mao2009/architecture-analyzer-rs | `4c65ae541db95631809e9e754f1ac204b2d58915` | 0.1.0 |
| `documentation-analyzer` | mao2009/documentation-analyzer-rs | `18b329e8ae0bfa9b5d035e8e0f72d9d3b87181db` | 0.1.0 |
| `quality-scope` | mao2009/quality-scope-analyzer-rs | `71428a27ff336781ad162f43c5a117c87c4f0582` | 0.1.0 |

Installation (official README procedures):

```sh
cargo install --path <repo>/crates/cargo-architecture --locked
cargo install --path <repo>/crates/documentation-analyzer-cli --locked
cargo install --path <repo>/crates/quality-scope-cli --locked
```

`ui-ux-analyzer-rs` was surveyed but not applied: zmd-rs has no UI.

## Contracts

- `architecture.contract.json`: layers `zmd_core` (core), `zmdtool` (cli),
  `zmd` (ffi); only cli→core and ffi→core are allowed; core cannot depend on
  its consumers; unclassified code is denied; `unsafe_policy` is `warn`
  because the C ABI necessarily contains documented `unsafe`.
- `documentation.contract.json`: README, docs and repository policy documents.
- `quality-scope.toml`: Issue #1 scope, budgets and the required check ids.

## Results

### Architecture

```sh
cargo architecture --manifest-path Cargo.toml \
  --contract architecture.contract.json check --format json-report
```

Outcome `PASS`, 0 errors, 84 warnings at the final v0.1.0 HEAD:

- 60 × AA-RS-006: `unsafe` is restricted by the contract (all in `zmd-ffi`;
  `zmd-core` is `#![forbid(unsafe_code)]`). Each occurrence is catalogued in
  `docs/unsafe-audit.md`.
- 24 × AA-RS-008: analysis incomplete due to macro expansion (`json!`,
  `thread_local!`) and `#[cfg]`-gated items. These are coverage warnings, not
  findings.

### Documentation

```sh
documentation-analyzer validate-contract --root .
documentation-analyzer check --root . --contract documentation.contract.json
```

`contract OK` and `OK: no diagnostics`.

### Quality scope

```sh
quality-scope --contract quality-scope.toml check --base <BASE> --head <HEAD>
quality-scope --contract quality-scope.toml converge --base <BASE> --head <HEAD> \
  --evidence <evidence.json>
```

Run after the final commit; the result is recorded in the PR. The contract
validates (`contract is valid`).

## Coverage limits

Architecture analysis is incomplete for macro-generated code and cfg-gated
items (24 × AA-RS-008). It is not a proof of absence of architecture violations.
Quality-scope checks scope/evidence consistency; it does not judge code
quality.

No false positive worth a feedback issue was confirmed. The `unsafe_policy`
has no per-crate exception mechanism, which forces a global `warn` for a
workspace with one FFI crate; this may be worth an upstream enhancement but was
not filed as a defect.
