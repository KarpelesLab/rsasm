#!/bin/bash
# GNU SFrame v3 for x86-64. Check both relocatable objects, then compare
# decoded rows after GNU ld has resolved PCs and discarded unused code.
set -euo pipefail
export LC_ALL=C
here=$(cd "$(dirname "$0")" && pwd)
built_root=$(cd "$here/../.." && pwd)
bin="${RSASM_ORACLES:-$built_root/target/oracles}/bin"
assembler="$bin/x86_64-elf-as"
linker="$bin/x86_64-elf-ld"
[ -x "$assembler" ] || assembler=as
[ -x "$linker" ] || linker=ld
if ! "$assembler" --help 2>/dev/null | grep -- '--gsframe-<N>' >/dev/null ||
   ! "$linker" -V 2>/dev/null | grep 'elf_x86_64' >/dev/null ||
   ! readelf --help 2>/dev/null | grep -- '--sframe' >/dev/null; then
    echo 'GNU x86-64 binutils with SFrame v3 support required, skipping' >&2
    exit 0
fi
if [ -z "${RSASM:-}" ]; then
    cargo build --quiet --manifest-path "$built_root/Cargo.toml" --no-default-features --features x86 --bin rsasm
fi
. "$here/../built.sh"
rsasm=$(built rsasm)
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT

cat > "$d/start.s" <<'ASM'
.globl _start
_start:
    .cfi_startproc
    .cfi_undefined %rip
    call work
    mov $60,%eax
    xor %edi,%edi
    syscall
    .cfi_endproc

.section .text.unused,"ax"
    .cfi_startproc
    ret
    .cfi_endproc
ASM
cat > "$d/work.s" <<'ASM'
.globl work
work:
    .cfi_startproc
    leaq 8(%rsp),%r10
    .cfi_def_cfa %r10,0
    andq $-32,%rsp
    pushq -8(%r10)
    pushq %rbp
    movq %rsp,%rbp
    .cfi_escape 0x10,6,2,0x76,0
    pushq %r10
    .cfi_escape 0x0f,3,0x76,0x78,6
    popq %r10
    .cfi_def_cfa %r10,0
    leave
    .cfi_restore %rbp
    leaq -8(%r10),%rsp
    .cfi_def_cfa %rsp,8
    ret
    .cfi_endproc
ASM

for part in start work; do
    "$assembler" --64 --gsframe-3 -o "$d/ref-$part.o" "$d/$part.s"
    "$rsasm" -a x86-64 --gsframe -o "$d/rs-$part.o" "$d/$part.s"
    for tool in ref rs; do
        readelf -Wx .sframe "$d/$tool-$part.o" > "$d/$tool.hex"
    done
    diff -u "$d/ref.hex" "$d/rs.hex"
done
for tool in ref rs; do
    "$linker" -m elf_x86_64 --gc-sections -e _start -o "$d/$tool" "$d/$tool-start.o" "$d/$tool-work.o"
    readelf --sframe -W "$d/$tool" > "$d/$tool.rows"
done
diff -u "$d/ref.rows" "$d/rs.rows"
readelf -lW "$d/rs" > "$d/headers"
grep -q 'GNU_SFRAME' "$d/headers"
grep -q 'SFRAME_F_FDE_SORTED' "$d/rs.rows"
grep -q 'Num FDEs: 2$' "$d/rs.rows"
grep -q 'RA undefined' "$d/rs.rows"
grep -q '(fp-8)' "$d/rs.rows"
echo 'x86-64 SFrame v3 objects and linked frame rows match GNU as'
