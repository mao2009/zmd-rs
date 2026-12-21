#!/usr/bin/env python3
"""Generate the unsafe-occurrence table for docs/unsafe-audit.md.

Every line containing `unsafe` in zmd-ffi/src/lib.rs is classified and emitted
with its line number and kind. The classification is intentionally simple; the
judgement for each kind is documented in docs/unsafe-audit.md.
"""
import re
import sys
from pathlib import Path

path = Path(__file__).resolve().parent.parent / "crates/zmd-ffi/src/lib.rs"
lines = path.read_text(encoding="utf-8").splitlines()

tests_start = next(
    (i for i, line in enumerate(lines, 1) if line.strip().startswith("mod tests")),
    len(lines) + 1,
)
rows = []
for number, line in enumerate(lines, 1):
    if "unsafe" not in line:
        continue
    stripped = line.strip()
    if number >= tests_start:
        kind = "T"
        note = "test-only call with valid pointers"
    elif "unsafe extern" in stripped:
        kind = "E"
        note = "FFI entry declaration"
    elif "CStr::from_ptr" in stripped:
        kind = "N"
        note = "C string borrow"
    elif "CString::from_raw" in stripped or "Box::from_raw" in stripped:
        kind = "R"
        note = "ownership reconstruction"
    elif "Box::into_raw" in stripped:
        kind = "P"
        note = "ownership transfer"
    elif "from_raw_parts_mut" in stripped:
        kind = "S"
        note = "caller buffer slice"
    elif "&*archive" in stripped or "&mut *entry" in stripped or "(*entry)" in stripped:
        kind = "H"
        note = "opaque handle dereference"
    elif "*out =" in stripped:
        kind = "O"
        note = "out-parameter write"
    else:
        kind = "?"
        note = "unclassified"
    rows.append((number, kind, note, stripped))

print("| Line | Kind | Note |")
print("| ---: | --- | --- |")
for number, kind, note, _ in rows:
    print(f"| {number} | {kind} | {note} |")

if any(kind == "?" for _, kind, _, _ in rows):
    print("\nUNCLASSIFIED LINES PRESENT", file=sys.stderr)
    sys.exit(1)
counts = {}
for _, kind, _, _ in rows:
    counts[kind] = counts.get(kind, 0) + 1
print(f"\nTotal: {len(rows)} occurrences; " + ", ".join(f"{k}={v}" for k, v in sorted(counts.items())), file=sys.stderr)
