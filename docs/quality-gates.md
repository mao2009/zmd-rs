# Quality gates and convergence

This document defines how the gates are executed, recorded and judged. It
separates three different decisions:

1. **quality-scope convergence** (`CONVERGENCE_ELIGIBLE`) - the contract, scope,
   budgets and evidence for one exact HEAD are consistent.
2. **Supervisor verdict** (`MERGE_READY` / `MERGE_READY_WITH_LIMITATIONS`) -
   independent review and technical judgement are also complete.
3. **Owner merge approval** - required separately. `MERGE_READY` is not an
   automatic merge permission, and `require_approval = false` only means that
   quality-scope does not add its own approval record on top of the technical
   convergence check.

## Gate inventory

| Check id | Gate | Evidence |
| --- | --- | --- |
| `fmt` | `cargo fmt --all -- --check` | command result |
| `check` | `cargo check --workspace --all-targets --locked` | command result |
| `clippy` | `cargo clippy --workspace --all-targets --locked -- -D warnings` | command result |
| `test` | `cargo test --workspace --all-targets --locked` (+ doc tests) | test counts |
| `doc` | `cargo doc --workspace --no-deps --locked` | command result |
| `build` | `cargo build --workspace --release --locked` | command result |
| `interop` | `tests/interop/run.sh` (Python `zipfile`, Info-ZIP, ZIP64) | script output |
| `c-abi` | `scripts/test-c-abi.sh` | C test output |
| `msrv` | `cargo +1.88 check --workspace --all-targets --locked` | command result |
| `fuzzing` | libFuzzer targets, bounded runs | `docs/fuzzing.md` |
| `security-audit` | `cargo deny check` + negative/security tests | `docs/security.md`, audit output |
| `perf` | `examples/bench` repeated runs | `docs/performance.md` |
| `mem` | RSS + allocation-counting tests | `docs/performance.md` |
| `analyzer` | analyzer-rs gates | `docs/analyzers.md` |
| `cross-target` | `cargo check` for Windows/macOS/Android/i686 | `docs/platforms.md` |
| `package` | `cargo package -p zmd-core` (+ dry-run notes) | package output |

quality-scope treats the check ids as opaque labels: it validates that each
required id has evidence pinned to the exact HEAD and contract digest with
status `pass`. It does **not** execute the commands. Execution and evidence
production are the Supervisor/CI responsibility.

## Change budget

| Item | Value |
| --- | --- |
| Before | 80 files / 6,000 added / 3,000 deleted |
| After | 120 files / 25,000 added / 8,000 deleted |
| Actual PR diff at `e4c68e9` (`origin/main..HEAD`) | 66 files / +12,079 / -0 |
| Reason | The contract belongs to parent Issue #1, which covers the whole v0.1.0 implementation PR, not one review round. |
| Permanence | PR-specific. Future issues should use a smaller contract; this is not a permanent global budget. |

Budgets produce `APPROVAL_REQUIRED`, not a quality verdict. No forbidden path,
required check id, approval rule or safety check was relaxed to make the gate
pass.

## Negative tests

All run against the contract and a real HEAD; none produced a pass:

| Scenario | Result |
| --- | --- |
| Required check failed (`test = fail`) | `ACCEPTANCE_FAILED` (exit 1) |
| Required check missing (`package`) | `EVIDENCE_MISSING` (exit 1) |
| Evidence from an older HEAD | `EVIDENCE_STALE` (exit 1) |
| Analyzer check failed | `ACCEPTANCE_FAILED` (exit 1) |
| Fuzzing crash reported | `ACCEPTANCE_FAILED` (exit 1) |
| Weakened candidate contract vs trusted contract | `QSA-CONTRACT-003 APPROVAL_REQUIRED` (exit 3) |
| Added-line budget exceeded | `QSA-BUDGET-002 APPROVAL_REQUIRED` (exit 3) |

## Analyzer feedback

No missing feature was confirmed: arbitrary check ids and external evidence are
already supported. The contract-tamper and budget checks worked as documented,
so no quality-scope feedback issue was filed.
