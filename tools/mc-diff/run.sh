#!/bin/bash
# Differential test against llvm-mc.
#
# Assembles the same source with rsasm and with `llvm-mc -filetype=obj`, then
# compares the .text bytes. llvm-mc covers every architecture this crate
# targets, which makes it the one oracle that can check all of them; GNU as
# only covers the host (see tools/gas-diff).
#
#   tools/mc-diff/run.sh              # every architecture with a corpus
#   tools/mc-diff/run.sh aarch64      # just one
#
# Corpora live in tools/mc-diff/<arch>.txt, one instruction per line, and
# optionally tools/mc-diff/<arch>-programs.txt, multi-line snippets separated
# by `=== <name>` lines. Snippets in tools/mc-diff/<arch>-relocs.txt are
# compared as whole objects: sections, symbols and relocations, as canon.sh
# prints them; one named `refused: ...` matches when both assemblers reject
# it. Lines in tools/mc-diff/<arch>-*-words.txt are one instruction of a
# fixed width each, and are assembled a few hundred at a time.
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)

# arch | rsasm arch name | llvm triple | extra llvm-mc flags | source header
#
# The header is put before every case, with `\n` between lines: that is how
# 16-bit mode and Intel syntax are asked for, since llvm-mc 22 cannot write an
# object for an `i8086` triple.
#
# `-riscv-add-build-attributes` is llvm-mc's switch for writing
# `.riscv.attributes` from the ISA it was given, which it does not do of its
# own accord and every RISC-V assembler does: without it the objects differ
# by that section alone.
#
# The `mips-pic` and `mips64-pic` keys are the same two targets with
# `-position-independent`, which is llvm-mc's only way of turning the `$gp`
# setup directives on: it does not act on `.abicalls` the way GNU as and
# rsasm do. Every snippet in those corpora says `.abicalls` all the same,
# since that is what rsasm reads, and it is also what makes llvm-mc's
# `EF_MIPS_PIC` and rsasm's agree.
# `+relax` is llvm-mc's switch for linker relaxation, which GNU as has on
# unless told otherwise and which rsasm therefore also has on. Without it
# llvm-mc resolves a reference to a label in its own section, where a relaxing
# assembler has to leave it to the linker, so the two would differ on every
# local branch. What they still differ on with it, and where rsasm follows GNU
# as instead, is in the heads of the RISC-V corpora.
ARCHES="
x86-64|x86-64|x86_64|
i386|i386|i386|
i386-intel|i386|i386||.intel_syntax noprefix
i8086|i386|i386||.code16
i8086-intel|i386|i386||.code16\\n.intel_syntax noprefix
x86-64-simd|x86-64|x86_64|
x86-64-simd-intel|x86-64|x86_64||.intel_syntax noprefix
x86-64-apx|x86-64|x86_64|
x86-64-apx-intel|x86-64|x86_64||.intel_syntax noprefix
i386-simd|i386|i386|
aarch64|aarch64|aarch64|-mattr=+v9.5a,+sve2,+sve2p1,+sve2-aes,+sve2-sha3,+sve2-sm4,+sve2-bitperm,+sve-aes2,+sve-b16b16,+sve-bfscale,+sve-f16f32mm,+crypto,+dotprod,+i8mm,+fullfp16,+bf16,+lse,+lse128,+lsui,+rcpc,+rand,+mte,+pauth,+fp16fml,+flagm,+sb,+ssbs,+predres,+ls64,+f64mm,+f32mm,+jsconv,+complxnum,+rcpc3,+cssc,+the,+d128,+lut,+faminmax,+fp8,+fp8fma,+fp8dot2,+fp8dot4,+sme,+sme2,+sme2p1,+lsfe,+lscp,+mops,+mops-go,+cmpbr,+sve2p2,+sve2p3,+gcs,+ite,+tev,+poe2
arm|arm|armv7|-mattr=+neon,+vfp4,+fp16
thumb|thumb|thumbv7|-mattr=+neon,+vfp4,+fp16
riscv32|riscv32|riscv32|-mattr=+m,+a,+f,+d,+c,+relax -riscv-add-build-attributes
riscv64|riscv64|riscv64|-mattr=+m,+a,+f,+d,+c,+relax -riscv-add-build-attributes
powerpc|powerpc|powerpc|
powerpc64|powerpc64|powerpc64|
powerpc64le|powerpc64le|powerpc64le|
mips|mips|mips|
mipsel|mipsel|mipsel|
mips64|mips64|mips64|
mips-pic|mips|mips|-position-independent
mips64-pic|mips64|mips64|-position-independent
sparc|sparc|sparc|
sparcv9|sparcv9|sparcv9|
"

command -v llvm-mc >/dev/null || { echo "llvm-mc not found; skipping" >&2; exit 0; }
command -v llvm-objcopy >/dev/null || { echo "llvm-objcopy not found; skipping" >&2; exit 0; }
command -v llvm-readobj >/dev/null || { echo "llvm-readobj not found; skipping" >&2; exit 0; }
# The corpora are verified against a specific LLVM, and other versions really do
# answer differently (see docs/verification.md). Say which one this run is using, so a
# difference can be told apart from version drift at a glance.
echo "oracle: $(llvm-mc --version | grep -m1 -oE 'LLVM version [0-9.]+')"
case "$(llvm-mc --version)" in
  *"LLVM version 22."*) ;;
  *) echo "warning: the corpora were verified against LLVM 22; expect version drift" >&2 ;;
esac
cargo build --quiet --manifest-path "$root/Cargo.toml" --all-features --example hexdump --bin rsasm || exit 1
built_root=$root
. "$here/../built.sh"
hexdump=$(built examples/hexdump) || exit 1
rsasm=$(built rsasm) || exit 1

pass=0
fail=0

mc() { # triple, flags, source on stdin
  local triple=$1 flags=$2 d
  d=$(mktemp -d)
  if ! llvm-mc -triple="$triple" $flags -filetype=obj -o "$d/o.o" > "$d/out" 2> "$d/err"; then
    echo "MC-ERROR: $(head -3 "$d/err" | tr '\n' ' ')"
    rm -rf "$d"; return
  fi
  llvm-objcopy -O binary --only-section=.text "$d/o.o" "$d/o.bin" 2>/dev/null
  xxd -p "$d/o.bin" | tr -d '\n' | sed 's/../& /g;s/ $//'
  echo
  rm -rf "$d"
}

with_header() { # header, source
  [ -n "$1" ] && printf '%b\n' "$1"
  printf '%s\n' "$2"
}

compare() { # arch, rsasm_arch, triple, flags, header, name, source
  local arch=$1 rs=$2 triple=$3 flags=$4 name=$6 src m r
  src=$(with_header "$5" "$7")
  m=$(printf '%s\n' "$src" | mc "$triple" "$flags")
  r=$(printf '%s\n' "$src" | "$hexdump" "$rs" 2>&1)
  if [ "$m" = "$r" ]; then
    pass=$((pass + 1))
  else
    fail=$((fail + 1))
    echo "### [$arch] $name"
    printf '%s\n' "$src" | sed 's/^/    /'
    echo "  llvm-mc: $m"
    echo "  rsasm:   $r"
  fi
}

# What two objects have to agree on, as canon.sh prints it: every allocated
# section's header fields and bytes, the global, weak and undefined symbols,
# and each relocation, with a symbol read the way a linker would read it.
#
# llvm-mc writes `.ARM.attributes` only where the source asks for one, and
# rsasm writes what GNU as writes into every ARM object, so the section is
# left out here; `tools/xas-diff` compares it against GNU as, which is the
# reference for ARM objects.
#
# `R_RISCV_RELAX` is left out for the same kind of reason. rsasm writes the
# marks GNU as writes, and llvm-mc under `+relax` writes them beside
# `R_RISCV_JAL`, `R_RISCV_TLS_GOT_HI20` and `R_RISCV_TLS_GD_HI20` as well,
# where GNU as leaves a jump and a thread-local slot alone. Which relocations
# carry a mark is checked against GNU as in `tests/riscv.rs`, and what the
# marks do is checked by `tools/link-diff`, which links every RISC-V program a
# second time with `--relax`.
canon() { # arch, object
  case "$1" in
    arm | thumb) "$here/canon.sh" --ignore .ARM.attributes "$2" ;;
    riscv32 | riscv64) "$here/canon.sh" --ignore-reloc R_RISCV_RELAX "$2" ;;
    *) "$here/canon.sh" "$2" ;;
  esac
}

compare_object() { # arch, rsasm_arch, triple, flags, header, name, source
  local arch=$1 rs=$2 triple=$3 flags=$4 name=$6 src m r d
  src=$(with_header "$5" "$7")
  d=$(mktemp -d)
  printf '%s\n' "$src" > "$d/in.s"
  if llvm-mc -triple="$triple" $flags -filetype=obj -o "$d/m.o" "$d/in.s" 2> "$d/err"; then
    m=$(canon "$arch" "$d/m.o")
  else
    m="MC-ERROR: $(head -3 "$d/err" | tr '\n' ' ')"
  fi
  if "$rsasm" -a "$rs" -o "$d/r.o" "$d/in.s" 2> "$d/err"; then
    r=$(canon "$arch" "$d/r.o")
  else
    r="RSASM-ERROR: $(head -3 "$d/err" | tr '\n' ' ')"
  fi
  rm -rf "$d"
  if [ "${name#refused: }" != "$name" ]; then
    # Both have to refuse it; matching output would mean neither did.
    if [ "${m#MC-ERROR}" != "$m" ] && [ "${r#RSASM-ERROR}" != "$r" ]; then
      pass=$((pass + 1))
      return
    fi
  elif [ "$m" = "$r" ]; then
    pass=$((pass + 1))
    return
  fi
  fail=$((fail + 1))
  echo "### [$arch] $name (object)"
  printf '%s\n' "$src" | sed 's/^/    /'
  echo "  llvm-mc:"
  printf '%s\n' "$m" | sed 's/^/    /'
  echo "  rsasm:"
  printf '%s\n' "$r" | sed 's/^/    /'
}

# Compares a batch of one-instruction lines at once. A fixed-width
# instruction set lets a batch that matches count as a match of every line in
# it; only a batch that differs is gone through a line at a time, to say
# which line it was.
batch=()
flush_batch() { # arch, rsasm_arch, triple, flags, header
  [ ${#batch[@]} -eq 0 ] && return 0
  local src m r l
  src=$(with_header "$5" "$(printf '%s\n' "${batch[@]}")")
  m=$(printf '%s\n' "$src" | mc "$3" "$4")
  r=$(printf '%s\n' "$src" | "$hexdump" "$2" 2>&1)
  if [ "$m" = "$r" ]; then
    pass=$((pass + ${#batch[@]}))
  else
    for l in "${batch[@]}"; do
      compare "$1" "$2" "$3" "$4" "$5" "$l" "$l"
    done
  fi
  batch=()
}

words() { # file, arch, rsasm_arch, triple, flags, header
  local file=$1 line
  shift
  while IFS= read -r line; do
    [ -z "$line" ] && continue
    case "$line" in \#*) continue ;; esac
    batch+=("$line")
    [ ${#batch[@]} -ge 200 ] && flush_batch "$@"
  done < "$file"
  flush_batch "$@"
}

# Runs `compare` or `compare_object` over each `=== name` snippet of a file.
snippets() { # file, compare function, arch, rsasm_arch, triple, flags, header
  local file=$1 fn=$2 snippet="" name="" line
  shift 2
  while IFS= read -r line; do
    case "$line" in
      "==="*)
        [ -n "$snippet" ] && "$fn" "$@" "$name" "$snippet"
        snippet=""; name="${line#=== }" ;;
      *) snippet="$snippet$line
" ;;
    esac
  done < "$file"
  [ -n "$snippet" ] && "$fn" "$@" "$name" "$snippet"
  return 0
}

run_arch() { # arch, rsasm_arch, triple, flags, header
  local arch=$1 rs=$2 triple=$3 flags=$4 header=$5
  local lines="$here/$arch.txt" progs="$here/$arch-programs.txt" objs="$here/$arch-relocs.txt"
  local before=$((pass + fail))

  if [ -f "$lines" ]; then
    while IFS= read -r line; do
      [ -z "$line" ] && continue
      case "$line" in \#*) continue ;; esac
      compare "$arch" "$rs" "$triple" "$flags" "$header" "$line" "$line"
    done < "$lines"
  fi

  local w
  for w in "$here/$arch"-*-words.txt; do
    [ -f "$w" ] && words "$w" "$arch" "$rs" "$triple" "$flags" "$header"
  done
  [ -f "$progs" ] && snippets "$progs" compare "$arch" "$rs" "$triple" "$flags" "$header"
  [ -f "$objs" ] && snippets "$objs" compare_object "$arch" "$rs" "$triple" "$flags" "$header"

  local n=$((pass + fail - before))
  [ "$n" -gt 0 ] && echo "[$arch] $n cases"
  return 0
}

wanted="${*:-}"
while IFS='|' read -r arch rs triple flags header; do
  [ -z "$arch" ] && continue
  if [ -n "$wanted" ]; then
    case " $wanted " in *" $arch "*) ;; *) continue ;; esac
  fi
  # Skip architectures that have no corpus yet.
  [ -f "$here/$arch.txt" ] || [ -f "$here/$arch-programs.txt" ] || [ -f "$here/$arch-relocs.txt" ] || continue
  run_arch "$arch" "$rs" "$triple" "$flags" "$header"
done <<< "$ARCHES"

echo "--- $pass matched, $fail differed"
[ "$fail" -eq 0 ]
