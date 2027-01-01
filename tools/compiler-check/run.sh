#!/usr/bin/env bash
# Exercise the assembler as a compiler driver sees it on x86-64 Linux.
# Pass --native for a clean Cargo build of the native dependencies, too.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
RSASM=$(realpath "${RSASM:-$here/../../target/release/rsasm}")
export RSASM
test -x "$RSASM"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
export AS_LOG=$tmp/assembler.log
# Preserve the full argument vector, stdin and exit status. Recording each
# invocation catches a compiler silently using its integrated assembler.
cat >as <<'SH'
#!/bin/sh
printf '%s\n' "${CARGO_PKG_NAME:-driver}" >> "$AS_LOG"
exec "$RSASM" "$@"
SH
chmod +x as

check_c() {
    : > "$AS_LOG"
    "$@" -B"$tmp/" -O2 -g -fPIC -ffunction-sections -fdata-sections \
        -c "$here/check.c" -o check.o
    test -s "$AS_LOG"
    readelf -sW check.o > symbols
    grep -Eq 'IFUNC .* dispatch$' symbols
    grep -Eq 'TLS .* counter$' symbols
    gcc -Wl,--gc-sections check.o -o check
    ./check
    readelf -SW check > sections
    grep -Fq ' .registrations ' sections
    if grep -Fq ' .build_only ' sections; then
        echo "linker retained an excluded section" >&2
        exit 1
    fi
    echo "passed compiler check with $*"
}

check_c gcc -w -pipe -fpatchable-function-entry=8
check_c gcc -masm=intel
check_c clang -fno-integrated-as -fbinutils-version=2.40 -fstack-size-section

# Exercise AMD-specific compiler output even on CI hosts without SSE4a.
# The generated code is only disassembled.
check_sse4a() {
    : > "$AS_LOG"
    "$@" -B"$tmp/" -O2 -msse4a -c "$here/sse4a.c" -o fields.o
    test -s "$AS_LOG"
    objdump -d fields.o > fields.txt
    for op in extrq insertq movntss movntsd; do
        grep -Eq "[[:space:]]$op[[:space:]]" fields.txt
    done
    echo "passed SSE4a compiler check with $*"
}

check_sse4a gcc
check_sse4a clang -fno-integrated-as -masm=intel

: > "$AS_LOG"
g++ -B"$tmp/" -std=c++17 -O2 "$here/inline.cc" -o inline
test -s "$AS_LOG"
./inline
readelf -sW inline > symbols
grep -Eq 'UNIQUE .* shared$' symbols

if [[ ${1:-} == --native ]]; then
    : > "$AS_LOG"
    export CC=gcc CFLAGS="-B$tmp/" CARGO_TARGET_DIR=$tmp/cargo
    cargo run --locked --release --manifest-path "$here/native/Cargo.toml"
    for package in ring aws-lc-sys libsqlite3-sys zstd-sys; do
        count=$(grep -cFx "$package" "$AS_LOG" || true)
        echo "$package used rsasm $count times"
        test "$count" -gt 0
    done
fi
