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
#   MC_DIFF_SINGLE=1 tools/mc-diff/run.sh x86-64  # isolate each x86 line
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
aarch64|aarch64|aarch64|-mattr=+v9.5a,+sve2,+sve2p1,+sve2-aes,+sve2-sha3,+sve2-sm4,+sve2-bitperm,+sve-aes2,+sve-b16b16,+sve-bfscale,+sve-f16f32mm,+crypto,+dotprod,+i8mm,+fullfp16,+bf16,+lse,+lse128,+lsui,+rcpc,+rand,+mte,+pauth,+fp16fml,+flagm,+sb,+ssbs,+predres,+ls64,+f64mm,+f32mm,+jsconv,+complxnum,+rcpc3,+cssc,+the,+d128,+lut,+faminmax,+fp8,+fp8fma,+fp8dot2,+fp8dot4,+sme,+sme2,+sme2p1,+sme2p2,+sme2p3,+sme-lutv2,+sme-f64f64,+sme-i16i64,+sme-f8f16,+sme-f8f32,+sme-f16f16,+sme-b16b16,+sme-mop4,+sme-tmop,+lsfe,+lscp,+mops,+mops-go,+cmpbr,+sve2p2,+sve2p3,+gcs,+ite,+tev,+poe2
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
mipsn32|mipsn32|mips64|-target-abi=n32
mipsn32el|mipsn32el|mips64el|-target-abi=n32 -position-independent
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
if [ -z "${RSASM:-}" ] || [ -z "${HEXDUMP:-}" ]; then
  cargo build --quiet --manifest-path "$root/Cargo.toml" --all-features --example hexdump --bin rsasm || exit 1
fi
built_root=$root
. "$here/../built.sh"
. "$here/compare-object.sh"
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
compare_object() { # arch, rsasm_arch, triple, flags, header, name, source
  local arch=$1 rs=$2 triple=$3 flags=$4 name=$6 src m r d
  src=$(with_header "$5" "$7")
  d=$(mktemp -d) || exit 1
  printf '%s\n' "$src" > "$d/in.s"
  llvm-mc -triple="$triple" $flags -filetype=obj -o "$d/ref.o" "$d/in.s" 2> "$d/ref.log"
  m=$?
  "$rsasm" -a "$rs" -o "$d/rs.o" "$d/in.s" 2> "$d/rs.log"
  r=$?
  case "$arch" in
    arm | thumb) set -- --ignore .ARM.attributes ;;
    # llvm-mc omits GNU floating-point attributes. xas-diff checks them.
    mips*) set -- --ignore .gnu.attributes ;;
    riscv32 | riscv64) set -- --ignore-reloc R_RISCV_RELAX ;;
    *) set -- ;;
  esac
  compare_elf_objects "$d" "$arch" "$name" "$m" "$r" "$@"
}

# With a fixed width the concatenation already gives every instruction's
# boundaries. For x86, append a length byte after each instruction. Reading
# from the end then recovers every boundary, even for adjacent identical bytes.
# On any difference rerun each original line for an isolated diagnostic.
batch=()
flush_batch() { # arch, rsasm_arch, triple, flags, header, [x86]
  local src m r l i n=${#batch[@]}
  [ "$n" -eq 0 ] && return 0
  if [ "${6:-}" = x86 ]; then
    src=
    for ((i = 0; i < n; i++)); do
      src+=".Lmc_diff_$i:
${batch[i]}
.byte . - .Lmc_diff_$i
"
    done
    src=$(with_header "$5" "$src")
  else
    src=$(with_header "$5" "$(printf '%s\n' "${batch[@]}")")
  fi
  # Require at least one space-separated hex byte per case.
  if m=$(printf '%s\n' "$src" | mc "$3" "$4") &&
     r=$(printf '%s\n' "$src" | "$hexdump" "$2" 2>&1) &&
     [ "$m" = "$r" ] && [ "${#r}" -ge "$((3 * n - 1))" ]; then
    pass=$((pass + n))
  else
    for l in "${batch[@]}"; do
      compare "$1" "$2" "$3" "$4" "$5" "$l" "$l"
    done
  fi
  batch=()
}

# Only ordinary instructions can share one translation unit. Isolate
# directives, labels, assignments, comments, multiple statements, local
# references, branches and standalone prefixes. A braced encoding selector
# on the same line still needs a complete, batchable mnemonic after it.
x86_batchable() {
  local LC_ALL=C line=$1
  case "$line" in
    *[.:@/]*|*';'*|*'#'*|*'\'*) return 1 ;;
    '{nf} '*|'{evex} '*|'{rex2} '*) line=${line#* } ;;
  esac
  # Allow a flag suffix like {dfv=zf}, but keep "name = value" isolated.
  [[ $line =~ ^[[:space:]]*([a-z][a-z0-9_]*)([[:space:]]+[^=[:space:]]|$) ]] || return 1
  case "${BASH_REMATCH[1]}" in
    j*|ljmp*|call*|lcall*|loop*|xbegin*) return 1 ;;
    lock|rep*|rex*|data*|addr*|[cdefgs]s|bnd|notrack|xacquire|xrelease|wait|fwait) return 1 ;;
  esac
  [[ ! $line =~ (^|[^[:alnum:]_])[0-9]+[bf]([^[:alnum:]_]|$) ]]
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
    local x86=0
    if [[ ${MC_DIFF_SINGLE:-0} != 1 && ( $rs = x86-64 || $rs = i386 ) ]]; then
      x86=1
    fi
    while IFS= read -r line || [ -n "$line" ]; do
      [ -z "$line" ] && continue
      case "$line" in \#*) continue ;; esac
      if (( x86 )) && x86_batchable "$line"; then
        batch+=("$line")
        [ ${#batch[@]} -ge 128 ] && flush_batch "$@" x86
      else
        (( x86 )) && flush_batch "$@" x86
        compare "$@" "$line" "$line"
      fi
    done < "$lines"
    (( x86 )) && flush_batch "$@" x86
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
