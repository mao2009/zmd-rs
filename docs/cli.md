# `zmdtool` CLI

```
zmdtool <COMMAND>

Commands:
  create    Create a ZMD archive from a manifest and files
  probe     Lightweight identification
  info      Manifest, probe and entry information
  list      List entries
  extract   Extract entries
  validate  Validate structure, manifest and references
  verify    Verify CRC32 and compute SHA-256
  add       Add or replace entries (atomic rebuild)
  remove    Remove entries (atomic rebuild)
  update    Update manifest fields (atomic rebuild)
```

Global `--help` and `--version` are provided by clap. Every inspecting command
accepts `--json` for machine-readable output. Data goes to stdout; errors and
warnings go to stderr.

## Exit codes

| Code | Meaning |
| ---: | --- |
| 0 | Success |
| 1 | I/O failure, ZIP failure or unsupported operation |
| 2 | Invalid ZMD structure, manifest, reference, limit or version |
| 3 | Integrity failure (CRC32/SHA-256 verification) |
| 4 | Refused for safety (unsafe path, overwrite, symlink destination) |

`verify` returns 3 when any entry fails. `validate` returns 2 on structural or
manifest problems.

## Examples

```sh
# Create from a manifest; roles (media/companion/manual/...) are derived
# from the manifest references.
zmdtool create game.zmd --manifest manifest.json \
  --file media/disc1.chd=disc1.chd \
  --file media/disc2/disc.cue=disc2/disc.cue \
  --file media/disc2/disc.bin=disc2/disc.bin \
  --file manuals/manual-en.pdf=manual-en.pdf \
  --compress          # DEFLATE non-media entries (media stays STORE)
  # --zip64 forces ZIP64 records; --overwrite allows replacing game.zmd

zmdtool probe game.zmd --json
zmdtool info game.zmd
zmdtool list game.zmd
zmdtool validate game.zmd
zmdtool verify game.zmd --json

# Whole archive or a single entry. No overwrite unless --overwrite.
zmdtool extract game.zmd out/
zmdtool extract game.zmd out/disc1.chd --entry media/disc1.chd

# Editing. --manifest replaces the manifest as part of the same atomic edit,
# which is required when adding/removing referenced entries.
zmdtool add game.zmd --manifest new.json --file docs/new.pdf=new.pdf
zmdtool remove game.zmd docs/new.pdf --manifest newer.json
zmdtool update game.zmd --title en="New Title" --platform ps1
zmdtool update game.zmd --manifest manifest.json
```

`--file` uses `NAME=PATH`, where `NAME` is the archive entry name.

## Safety behaviour

- `create` refuses to overwrite by default.
- `add`/`remove`/`update` rebuild into a temporary file and replace the archive
  only on success.
- `remove` and manifest changes that would leave a dangling reference are
  rejected; supply a manifest that no longer references the entry.
- `extract` refuses symlinked parents, non-regular existing files, and (unless
  `--overwrite`) existing files.
- Unknown optional manifest fields are preserved by edits.
