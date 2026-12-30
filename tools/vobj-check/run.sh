#!/bin/bash
# Assemble two modules separately, link at a nonzero address and verify the
# complete image, including the instruction bits outside relocation fields.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
built_root=$root
. "$root/tools/built.sh"
rsasm=$(built rsasm)
refs=${RSASM_ORACLES:-$root/target/oracles}/bin
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

check() { # cpu link-address caller callee [flat-byte-address [trailing-bss-size]]
  local cpu=$1 base=$2 caller=$3 callee=$4 flat=${5:-$2}
  echo "linking $cpu at $base"
  printf '%s\n' "$caller" > "$tmp/client.s"
  printf '%s\n' "$callee" > "$tmp/server.s"
  for f in client server; do
    "$rsasm" -a "$cpu" -f vobj -o "$tmp/$f.o" "$tmp/$f.s"
  done
  "$rsasm" -a "$cpu" -f bin --base "$flat" -o "$tmp/flat" "$tmp/client.s" "$tmp/server.s"
  "$refs/vlink" -brawbin1 -Ttext "$base" -o "$tmp/image" "$tmp/client.o" "$tmp/server.o"
  # rawbin1 includes trailing BSS while a flat rsasm image ends with data.
  if [ -n "${6:-}" ]; then truncate -s "+$6" "$tmp/flat"; fi
  cmp "$tmp/flat" "$tmp/image"
}

check 6502 0x10f3 $' .import ext\n lda #<(ext+1)\n ldx #>(ext+1)\n jsr ext+5\n jmp after\nafter: bne ext' $' .export ext\next: rts'
# A provider assembled by vasm, including the carry into the high byte.
printf ' global ext\next: rts\n' > "$tmp/provider.s"
"$refs/vasm6502_oldstyle" -quiet -Fvobj -o "$tmp/provider.o" "$tmp/provider.s"
"$refs/vlink" -brawbin1 -Ttext 0x10f3 -o "$tmp/mixed" "$tmp/client.o" "$tmp/provider.o"
cmp "$tmp/flat" "$tmp/mixed"
printf '\xa9\x00\xa2\x11\x20\x04\x11\x4c\xfd\x10\xd0\x00\x60' > "$tmp/expected"
cmp "$tmp/expected" "$tmp/mixed"
check 65816 0x123400 $' lda #^ext\n jsl ext\n mvn ext,ext' $' .export ext\next: rtl'
check z80 0x8000 $' call ext\n jp ext+1\n jr ext' $' .globl ext\next: ret'
check 6809 0x1200 $' setdp $12\n direct ext\n lda ext+1\n sta ext\n ldx >ext' $' .global ext\next: fcb 20,40'
check 6809 0x8000 $' jsr ext\n ldx #ext\n bra ext' $' .globl ext\next: rts'
check jaguar-gpu 0x123400 $' movei #ext,r1\n nop' $' .globl ext\next: nop'
check 8051 0x8000 $' lcall ext\n mov dptr,#ext' $' .globl ext\next: ret'
check 8052 0x8000 $' mov rcap2l,#1\n lcall ext\n mov dptr,#ext' $' .globl ext\next: ret'
check pdp11 0x2000 $' mov #ext,r0\n mov ext,r1' $' .globl ext\next: rts pc'
check tr3200 0x2000000 $' mov %r0,ext\n call ext' $' .globl ext\next: ret'
check 6800 0x2000 $' jsr ext' $' .global ext\next: rts'
check 68hc12 0x2000 $' jsr ext' $' .global ext\next: rts'
check spc700 0x0200 $' call ext' $' .global ext\next: ret'
check sweet16 0x2000 $' set r1,ext' $' .global ext\next: rtn'
check 78k0 0x2000 $' CALL !ext' $' .global ext\next: RET'
# vlink's addresses count words. Keep ext out of short-branch range so
# assembling the two files together must also use the long conditional.
check unsp11 0x120000 $'foo: call ext+2\n goto foo\n ljne ext\n jmp last\n nop\nlast: nop\n .space 160' $' .global ext\next: retf' 0x240000
# Code, initialized data, and uninitialized storage. The data refers back
# to the start of code and the imported routine follows the three-byte LD.
check z80 0x2000 $' .global start\nstart: ld hl,ext\n .data\n .word start\n .bss\n .space 8\n .text' $' .global ext\next: ret' 0x2000 8
