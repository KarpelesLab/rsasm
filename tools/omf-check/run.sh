#!/bin/bash
# Exercise both halves of OMF fixups after public segments have been combined.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
built_root=$root
. "$root/tools/built.sh"
rsasm=$(built rsasm)
rsasm=$(realpath "$rsasm")
if ! jwlink=$(command -v "${JWLINK:-jwlink}") || [[ ! -x "$jwlink" ]]; then
    echo "JWlink executable not found. Set JWLINK to the linker path." >&2
    exit 1
fi
jwlink=$(realpath "$jwlink")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for f in entry respond absolute test32 more32; do
    fmt=obj
    if [[ $f == *32 ]]; then fmt=omf32; fi
    "$rsasm" -d nasm -f "$fmt" "tools/omf-check/$f.asm" -o "$tmp/$f.obj"
done
"$rsasm" -g -d nasm -f obj tools/omf-check/absolute.asm -o "$tmp/debug.obj"
cd "$tmp"
"$jwlink" format dos name dos.exe file entry.obj,respond.obj
"$jwlink" format dos name absolute.exe file absolute.obj
"$jwlink" debug lines format dos name debug.exe file debug.obj
"$jwlink" format windows pe name win.exe file test32.obj,more32.obj
python3 - <<'PY'
from pathlib import Path
from struct import unpack_from

dos = Path("dos.exe").read_bytes()
assert dos[:2] == b"MZ"
count, paragraphs = unpack_from("<HH", dos, 6)
table, = unpack_from("<H", dos, 24)
sites = [unpack_from("<HH", dos, table+4*i) for i in range(count)]
assert sorted(seg*16+off for off, seg in sites) == [1, 9, 12, 20, 58]
image = dos[16*paragraphs:]
# The second data segment begins one paragraph after its group's frame.
assert image[:14] == bytes.fromhex("b80200 8ed8 ba1000 bb0200 b90300")
assert image[14:22] == bytes.fromhex("e80f00 9a24000000")
assert image[32:37] == bytes.fromhex("b81600 c3 cb")
assert image[48:] == b"Hello$" + bytes.fromhex("1000 0000 0000")

absolute = Path("absolute.exe").read_bytes()
count, paragraphs = unpack_from("<HH", absolute, 6)
assert count == 0  # Both selectors are fixed, even under relocation.
assert absolute[16*paragraphs:] == bytes.fromhex("b800b8 bb00b8 b91000 ba0000 b8004c cd21")

debug = Path("debug.exe").read_bytes()
start = 16 * unpack_from("<H", debug, 8)[0]
assert debug[start:start+17] == absolute[16*paragraphs:]

pe = Path("win.exe").read_bytes()
header, = unpack_from("<I", pe, 60)
assert pe[header:header+6] == b"PE\0\0\x4c\x01"
optsz, = unpack_from("<H", pe, header+20)
base, = unpack_from("<I", pe, header+24+28)
sections = header+24+optsz
code_va, _, code = unpack_from("<III", pe, sections+12)
data_va, _, data = unpack_from("<III", pe, sections+52)
assert pe[code] == 0xb8 and unpack_from("<I", pe, code+1)[0] == base+data_va
assert pe[code+5:code+11] == bytes.fromhex("e806000000 c3")
assert unpack_from("<I", pe, data)[0] == base+code_va+16
print("OMF linked DOS and PE32 images verified")
PY
