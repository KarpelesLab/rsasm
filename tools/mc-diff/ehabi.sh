#!/bin/bash
# Check ARM and Thumb exception tables from compiler-generated C++.
# The test needs no C++ headers, runtime libraries or target sysroot.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
built_root=$(cd "$here/../.." && pwd)

for tool in clang++ llvm-mc llvm-readobj llvm-objcopy xxd; do
  command -v "$tool" >/dev/null || { echo "$tool not found, skipping EHABI check" >&2; exit 0; }
done
cargo build --quiet --locked --manifest-path "$built_root/Cargo.toml" --all-features --bin rsasm
. "$here/../built.sh"
rsasm=$(built rsasm)
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT

cat > "$d/except.cpp" <<'CPP'
extern void might_throw(int);
struct S { ~S(); };
int test(int i) {
  S s;
  try { might_throw(i); }
  catch (int n) { return n; }
  catch (...) { return -1; }
  return 0;
}
CPP

# A typed catch, a catch-all and an object with a destructor exercise
# type references, landing pads and cleanup during stack unwinding.
canonical() {
  # LLVM always starts .text at alignment 4. Like GNU as, rsasm can
  # use 2 for Thumb. Check the alignment of the exception tables.
  "$here/canon.sh" --ignore .ARM.attributes "$1" > "$d/obj.txt"
  awk -v arch="$arch" '
    $1 == "symbol" { next }
    arch == "thumb" && $1 == "section" && $2 == ".text" { sub(/ align=[24]$/, "") }
    { print }
  ' "$d/obj.txt"
  # The order of undefined symbols depends on when each assembler resolves
  # a forward reference. The relocation comparison already uses names.
  grep '^symbol ' "$d/obj.txt" | LC_ALL=C sort
}

linkers=()
gnu="${RSASM_ORACLES:-$built_root/target/oracles}/bin/arm-none-eabi-ld"
if [ -x "$gnu" ]; then linkers+=("$gnu"); fi
if command -v ld.lld >/dev/null; then linkers+=(ld.lld); fi
if [ "${#linkers[@]}" = 0 ]; then
  echo "No ARM linker available, skipping relocatable links" >&2
fi

for target in armv7-none-eabi armv7-linux-gnueabihf; do
  for arch in arm thumb; do
    for opt in -O0 -O1 -O2 -Oz; do
      clang++ --target="$target" -m"$arch" "$opt" -fexceptions -S "$d/except.cpp" -o "$d/except.s"
      llvm-mc -filetype=obj -triple="${arch}v7" -mattr=+neon,+vfp4 "$d/except.s" -o "$d/llvm.o"
      "$rsasm" -a "$arch" "$d/except.s" -o "$d/rsasm.o"
      canonical "$d/llvm.o" > "$d/llvm.txt"
      canonical "$d/rsasm.o" > "$d/rsasm.txt"
      diff -u "$d/llvm.txt" "$d/rsasm.txt"
      grep -q 'R_ARM_PREL31 __gxx_personality_v0' "$d/rsasm.txt"
      grep -q 'R_ARM_TARGET2 _ZTIi' "$d/rsasm.txt"
      for linker in "${linkers[@]}"; do
        "$linker" -r "$d/rsasm.o" -o "$d/linked.o"
      done
      echo "$target $arch $opt matched llvm-mc, ${#linkers[@]} relocatable links checked"
    done
  done
done
