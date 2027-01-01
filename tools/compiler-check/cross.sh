#!/usr/bin/env bash
# Generate assembly without target libraries. Exercise the complete object
# path and verify enough of the output to catch accidental empty compiles.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
RSASM=$(realpath "${RSASM:-$here/../../target/release/rsasm}")
test -x "$RSASM"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"

check() {
    local target=$1 format=$2 verify=output.o
    shift 2
    local -a cc=() assembler=()
    case $target in
        *apple*) ;;
        *windows*) cc+=(-fno-integrated-as -gdwarf-4) ;;
        *) cc+=(-fno-integrated-as -fPIC) ;;
    esac
    case $target in
        sparc*-*) assembler+=(-KPIC) ;;
        mipsel-*) assembler+=(-march=mips32r2) ;;
        mips64-*) assembler+=(-march=mips64r2) ;;
    esac
    echo "Checking $target"
    clang --target="$target" -ffreestanding -O2 -g "${cc[@]}" "$@" \
        -S "$here/cross.c" -o input.s
    "$RSASM" -a "$target" "${assembler[@]}" -o output.o input.s
    llvm-readobj --file-headers --relocations output.o > object.txt
    grep -Fxq "Format: $format" object.txt
    grep -Eq '[[:space:]]_?f1([[:space:]]|$)' object.txt
    llvm-nm --extern-only --format=posix output.o > symbols.txt
    grep -Eq '^_?f1 U ' symbols.txt
    # ELFv1 exports the function descriptor in .opd.
    grep -Eq '^_?read_and_call [TD] ' symbols.txt
    grep -Eq '^_?total [TD] ' symbols.txt
    if [[ $format == elf* ]]; then
        grep -Eq '^increment [TD] ' symbols.txt
        if [[ $target == sparc* ]]; then
            grep -Fq 'R_SPARC_PC22 _GLOBAL_OFFSET_TABLE_' object.txt
            grep -Fq 'R_SPARC_PC10 _GLOBAL_OFFSET_TABLE_' object.txt
            grep -Fq 'R_SPARC_GOT22 external ' object.txt
            grep -Fq 'R_SPARC_GOT10 external ' object.txt
            grep -Fq 'R_SPARC_WPLT30 f1 ' object.txt
        fi
        # LLD implements EM_SPARCV9, but lacks the 32-bit EM_SPARC target.
        if [[ $format != elf32-sparc ]]; then
            ld.lld -r -o combined.o output.o
            test -s combined.o
        fi
    fi
    if [[ $format == elf32-x86-64 || $format == elf32-i386 ]]; then
        # LLVM 22 cannot apply all x32 debug relocations and can crash
        # inspecting a relocatable file. Resolve the references first.
        # This also exercises TLS relaxation in both ELF32 ABIs.
        "$RSASM" -a "$target" -o defs.o - <<'ASM'
        .comm external,4,4
        .globl f1
        .type f1,@function
f1:     ret
ASM
        ld.lld -e read_and_call -o linked output.o defs.o
        verify=linked
    fi
    if ! llvm-dwarfdump --verify "$verify" > verify.log 2>&1; then
        cat verify.log >&2
        return 1
    fi
    grep -Eq 'Verifying unit: .*cross\.c' verify.log
    grep -Fq 'No errors.' verify.log
}

check aarch64-linux-gnu elf64-littleaarch64 -march=armv8.6-a+sve2 -mbranch-protection=standard
check arm-linux-gnueabihf elf32-littlearm -march=armv7-a -mfpu=neon
check thumbv7-linux-gnueabihf elf32-littlearm -march=armv7-a -mthumb -mfpu=neon
check riscv64-linux-gnu elf64-littleriscv -march=rv64gcv_zba_zbb_zbs
check powerpc64le-linux-gnu elf64-powerpcle -mcpu=power10
check powerpc64-linux-gnu elf64-powerpc -mcpu=power8
check powerpc-linux-gnu elf32-powerpc
check sparc-linux-gnu elf32-sparc -mcpu=v8
check sparc64-linux-gnu elf64-sparc
check mipsel-linux-gnu elf32-mips -march=mips32r2
check mips64-linux-gnuabi64 elf64-mips -march=mips64r2
check x86_64-linux-gnux32 elf32-x86-64
check i386-linux-gnu elf32-i386
check x86_64-w64-windows-gnu COFF-x86-64
check i386-w64-windows-gnu COFF-i386
check arm64-apple-macos12 'Mach-O arm64'
check x86_64-apple-macos12 'Mach-O 64-bit x86-64'
