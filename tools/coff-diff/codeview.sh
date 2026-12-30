#!/bin/bash
# A live check alongside the saved examples in *-codeview.txt. Compare
# complete objects from Clang-generated assembly. When the PDB tools are
# available, link the rsasm objects and read the linked debug information.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
built_root=$(cd "$here/../.." && pwd)

for tool in clang llvm-mc llvm-readobj; do
  command -v "$tool" >/dev/null || { echo "$tool not found, skipping CodeView check" >&2; exit 0; }
done
pdb=0
if command -v lld-link >/dev/null && command -v llvm-pdbutil >/dev/null; then
  pdb=1
else
  echo "lld-link or llvm-pdbutil missing, skipping the linked PDB check" >&2
fi

cargo build --quiet --locked --manifest-path "$built_root/Cargo.toml" --all-features --bin rsasm
. "$here/../built.sh"
rsasm=$(built rsasm)
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT

# Only compare objects assembled from the same .s file. The compiler's
# paths, checksums and versions belong to the local test environment.
assemble() { # basename, compiler arguments...
  local name=$1
  shift
  clang --target="$triple" -g -gcodeview -S "$@" -o "$d/$name.s" "$here/codeview.c"
  llvm-mc -filetype=obj -triple="$triple" "$d/$name.s" -o "$d/$name.llvm.obj"
  "$rsasm" -a "$arch-windows-msvc" -o "$d/$name.obj" "$d/$name.s"
  cmp "$d/$name.llvm.obj" "$d/$name.obj"
}

for target in i386:i686:x86 x86_64:x86_64:x64 aarch64:aarch64:arm64; do
  IFS=: read -r arch cpu machine <<<"$target"
  triple=$cpu-windows-msvc
  assemble helper -O2 -DBUILD_HELPER
  for opt in -O0 -O2; do
    assemble main "$opt"
    llvm-readobj --codeview "$d/main.obj" >"$d/decoded"
    grep -q 'S_INLINESITE ' "$d/decoded"
    grep -q 'S_DEFRANGE_' "$d/decoded"
    if [ "$arch" = i386 ]; then
      grep -q 'FrameData (0xF5)' "$d/decoded"
    fi
    echo "$triple $opt matched llvm-mc and decoded with llvm-readobj"
    if [ "$pdb" = 1 ]; then
      lld-link /machine:"$machine" /entry:calculate /subsystem:console /nodefaultlib \
        /debug /pdb:"$d/main.pdb" /out:"$d/main.exe" "$d/main.obj" "$d/helper.obj"
      llvm-pdbutil dump --symbols --fpo --il -l "$d/main.pdb" >"$d/linked"
      grep -q 'S_INLINESITE ' "$d/linked"
      grep -q 'S_DEFRANGE_' "$d/linked"
      if [ "$arch" = i386 ]; then
        grep -q '\.raSearch' "$d/linked"
      fi
      echo "$triple $opt linked and decoded with llvm-pdbutil"
    fi
  done
done
