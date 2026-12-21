#!/bin/sh
# Independent interoperability test.
#
# Verifies zmd-rs archives with Python's standard zipfile module and Info-ZIP
# `unzip`, and verifies archives produced by Python with zmdtool. Requires
# python3, unzip and zipinfo.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
tool=${ZMDTOOL:-"$root/target/debug/zmdtool"}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo build -q -p zmd-cli
command -v python3 >/dev/null
command -v unzip >/dev/null

cd "$work"
mkdir -p media docs
head -c 200000 /dev/urandom > media/disc1.bin
head -c 1000 /dev/urandom > media/disc2.bin
printf 'manual page one\n%.0s' $(seq 1 500) > docs/manual.txt

cat > manifest.json <<'EOF'
{
  "format": "ZMD",
  "version": "0.1.0-draft",
  "game": {"platform": "ps1", "titles": {"en": "Interop", "ja": "相互運用"}},
  "media": [
    {"id": "disc1", "type": "optical-disc", "format": "bin-cue", "entry": "media/disc1.bin", "sequence": 1},
    {"id": "disc2", "type": "optical-disc", "format": "bin-cue", "entry": "media/disc2.bin", "sequence": 2}
  ]
}
EOF

echo "== zmdtool -> python/unzip =="
"$tool" create game.zmd --manifest manifest.json \
    --file media/disc1.bin=media/disc1.bin \
    --file media/disc2.bin=media/disc2.bin \
    --file docs/manual.txt=docs/manual.txt \
    --compress
unzip -t game.zmd >/dev/null
python3 - <<'PY'
import hashlib, zipfile
z = zipfile.ZipFile('game.zmd')
assert z.testzip() is None
for name in ('media/disc1.bin', 'media/disc2.bin'):
    info = z.getinfo(name)
    assert info.compress_type == zipfile.ZIP_STORED, (name, info.compress_type)
    assert z.read(name) == open(name, 'rb').read(), name
assert z.getinfo('docs/manual.txt').compress_type == zipfile.ZIP_DEFLATED
assert z.read('docs/manual.txt') == open('docs/manual.txt', 'rb').read()
import json
assert json.loads(z.read('manifest.json')) == json.load(open('manifest.json'))
print('python: OK', z.namelist())
PY

echo "== python -> zmdtool =="
python3 - <<'PY'
import json, zipfile
m = json.load(open('manifest.json'))
with zipfile.ZipFile('py.zmd', 'w', zipfile.ZIP_STORED, allowZip64=True) as z:
    z.writestr('media/disc1.bin', open('media/disc1.bin', 'rb').read())
    z.writestr('media/disc2.bin', open('media/disc2.bin', 'rb').read())
    z.writestr('docs/説明.txt', b'hello' * 1000, compress_type=zipfile.ZIP_DEFLATED)
    # Force ZIP64 records for a small entry.
    with z.open('docs/zip64.txt', 'w', force_zip64=True) as f:
        f.write(b'zip64 payload')
    z.writestr('manifest.json', json.dumps(m, ensure_ascii=False))
PY
"$tool" validate py.zmd
"$tool" verify py.zmd >/dev/null
mkdir -p pyout
"$tool" extract py.zmd pyout
cmp media/disc1.bin pyout/media/disc1.bin
cmp media/disc2.bin pyout/media/disc2.bin
python3 -c "print('hello'*1000, end='')" > expected.txt
cmp expected.txt pyout/docs/説明.txt

echo "== forced ZIP64 output =="
"$tool" create zip64.zmd --manifest manifest.json \
    --file media/disc1.bin=media/disc1.bin \
    --file media/disc2.bin=media/disc2.bin \
    --zip64
python3 -c "import zipfile; z=zipfile.ZipFile('zip64.zmd'); assert z.testzip() is None; print('zip64: OK', len(z.namelist()))"
unzip -t zip64.zmd >/dev/null

echo "INTEROP OK"
