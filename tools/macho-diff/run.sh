#!/bin/bash
# Differential test of Mach-O objects against llvm-mc.
#
# Assembles the same source with `rsasm -a <triple>` and with
# `llvm-mc -triple=<triple> -filetype=obj`, and compares the two objects as
# canon.sh prints them: header, load commands, every section's header and
# bytes, the symbol table and each relocation.
#
#   tools/macho-diff/run.sh              # every machine with a corpus
#   tools/macho-diff/run.sh arm64        # just one
#   tools/macho-diff/run.sh deployment   # deployment triples and frames
#
# Corpora live in tools/macho-diff/<arch>.txt, one statement per line, each
# assembled as a file of its own, and in tools/macho-diff/<arch>-programs.txt
# and <arch>-dwarf.txt, multi-line snippets separated by `=== <name>` lines. A
# line in the first can hold several statements separated by `;`, which becomes
# a new line before either assembler sees it (Darwin's arm64 assembly comments
# with `;`). The machine's llvm-mc corpora in tools/mc-diff run as well, in the
# same way.
#
# The DWARF corpora are here rather than in tools/dwarf-diff because llvm-mc is
# the reference for a whole Mach-O object, so the debugging sections are
# compared along with the segment, the symbol table and the relocations that
# reach into them. A case named `=== <name> | -g` (or `| --gdwarf-<n>`) is
# assembled with that flag, as tools/dwarf-diff spells it.
#
# Matching objects are also compared byte for byte, and the count printed;
# set MACHO_DIFF_BYTES=1 to list the ones that only match canonically.
#
# A case both assemblers refuse counts as a match: Mach-O has no relocation
# for a good many things ELF can express (`adr` to another atom, a 32-bit
# absolute address on x86-64), and refusing those is part of what is checked.
#
# tools/macho-diff/<arch>-skip.txt, where there is one, lists lines of the
# shared corpus that are not compared at all, and says why; the count is
# printed with the arch's.
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)

# arch | rsasm target | llvm triple | the machine's corpus in tools/mc-diff
#      [| the flags llvm-mc needs for that corpus]
#
# The arm64 flags are the ones tools/mc-diff passes for `aarch64`, copied
# exactly: the corpus it shares has SIMD, SVE, SME, the memory copies and the
# floating-point atomics in it, and llvm-mc enables none of them for a bare
# triple. rsasm assembles every extension its backend has, whatever the
# object format.
#
# A triple naming a release of macOS is a row of its own, since the
# deployment target changes the whole object: it writes a version load
# command, and from 10.6 on it gives x86-64 a compact unwind table. Those
# rows share no corpus with tools/mc-diff; the instructions are the same
# whatever the deployment target, and the plain triples check them.
ARCHES="
x86-64|x86_64-apple-macos|x86_64-apple-macos|x86-64
i386|i386-apple-macos|i386-apple-macos|i386
i386-10.6|i386-apple-macos10.6|i386-apple-macos10.6|
x86-64-10.5|x86_64-apple-macos10.5|x86_64-apple-macos10.5|
x86-64-10.6|x86_64-apple-macos10.6|x86_64-apple-macos10.6|
x86-64-14|x86_64-apple-macos14.1.2|x86_64-apple-macos14.1.2|
x86-64-darwin|x86_64-apple-darwin19|x86_64-apple-darwin19|
armv7|armv7-apple-ios9.0|armv7-apple-ios9.0|arm|-mattr=+neon,+vfp4,+fp16
thumbv7|thumbv7-apple-ios9.0|thumbv7-apple-ios9.0|thumb|-mattr=+neon,+vfp4,+fp16
arm64-10.6|arm64-apple-macos10.6|arm64-apple-macos10.6|
arm64|arm64-apple-macos|arm64-apple-macos|aarch64|-mattr=+v9.5a,+sve2,+sve2p1,+sve2-aes,+sve2-sha3,+sve2-sm4,+sve2-bitperm,+sve-aes2,+sve-b16b16,+sve-bfscale,+sve-f16f32mm,+crypto,+dotprod,+i8mm,+fullfp16,+bf16,+lse,+lse128,+lsui,+rcpc,+rand,+mte,+pauth,+fp16fml,+flagm,+sb,+ssbs,+predres,+ls64,+f64mm,+f32mm,+jsconv,+complxnum,+rcpc3,+cssc,+the,+d128,+lut,+faminmax,+fp8,+fp8fma,+fp8dot2,+fp8dot4,+sme,+sme2,+sme2p1,+lsfe,+lscp,+mops,+mops-go,+cmpbr,+sve2p2,+sve2p3,+gcs,+ite,+tev,+poe2
"

for tool in llvm-mc llvm-readobj llvm-objdump; do
  command -v "$tool" >/dev/null || { echo "$tool not found; skipping" >&2; exit 0; }
done
echo "oracle: $(llvm-mc --version | grep -m1 -oE 'LLVM version [0-9.]+')"
case "$(llvm-mc --version)" in
  *"LLVM version 22."*) ;;
  *) echo "warning: the corpora were verified against LLVM 22; expect version drift" >&2 ;;
esac
cargo build --quiet --manifest-path "$root/Cargo.toml" --all-features --bin rsasm || exit 1
built_root=$root
. "$here/../built.sh"
rsasm=$(built rsasm) || exit 1
# What `-g` names as the producer of the unit: llvm-mc reads this, and rsasm
# reads it for exactly this comparison.
export DEBUG_PRODUCER=reference

pass=0
fail=0
identical=0
skipped=0

compare() { # arch, rsasm target, triple, flags, name, source, case flag
  local arch=$1 target=$2 triple=$3 flags=$4 name=$5 src=$6 flag=${7-} m r d mcflag
  # LLVM only accepts ARM .arch in ELF. Keep these multi-architecture
  # programs in mc-diff where the directive can actually be exercised.
  if [[ ( "$arch" = armv7 || "$arch" = thumbv7 ) && "$src" = ".arch "* ]]; then
    skipped=$((skipped + 1))
    return
  fi
  d=$(mktemp -d)
  printf '%s\n' "$src" > "$d/in.s"
  case "$flag" in
    "") mcflag= ;;
    -g) mcflag=-g ;;
    --gdwarf-*) mcflag="-g -dwarf-version=${flag#--gdwarf-}" ;;
    *) echo "unknown flag in [$arch] $name: $flag" >&2; exit 1 ;;
  esac
  # Both assemblers run in the scratch directory and name the source the same
  # way, since `-g` puts the file's name and the directory in the unit.
  if (cd "$d" && llvm-mc -triple="$triple" $flags $mcflag -filetype=obj -o m.o in.s) 2> "$d/merr"
  then
    m=accepted
  else
    m="refused"
  fi
  if (cd "$d" && "$rsasm" -a "$target" $flag -o r.o in.s) 2> "$d/rerr"; then
    r=accepted
  else
    r="refused"
  fi
  # Most successful pairs are identical. Avoid starting four LLVM tools
  # per case unless there is an actual difference to interpret.
  if [ "$m" = accepted ] && [ "$r" = accepted ]; then
    if cmp -s "$d/m.o" "$d/r.o"; then
      pass=$((pass + 1))
      identical=$((identical + 1))
      rm -rf "$d"
      return
    fi
    m=$("$here/canon.sh" "$d/m.o") || exit 1
    r=$("$here/canon.sh" "$d/r.o") || exit 1
  fi
  if [ "$m" = "$r" ]; then
    pass=$((pass + 1))
    if [ "$m" != refused ] && [ -n "${MACHO_DIFF_BYTES:-}" ]; then
      echo "### [$arch] $name (equal, but not byte for byte)"
    fi
  else
    fail=$((fail + 1))
    echo "### [$arch] $name"
    printf '%s\n' "$src" | sed 's/^/    /'
    if [ "$m" = refused ] || [ "$r" = refused ]; then
      echo "  llvm-mc: $( [ "$m" = refused ] && head -2 "$d/merr" | tr '\n' ' ' || echo accepted)"
      echo "  rsasm:   $( [ "$r" = refused ] && head -2 "$d/rerr" | tr '\n' ' ' || echo accepted)"
    else
      diff <(printf '%s\n' "$m") <(printf '%s\n' "$r") | sed 's/^/  /'
    fi
  fi
  rm -rf "$d"
}

# Runs `compare` over each `=== name` snippet of a file, leaving whatever
# comes before the first one to be a comment. `=== name | -g` (or
# `| --gdwarf-<n>`) assembles that one with the flag, as tools/dwarf-diff has
# it.
snippets() { # file, arch, rsasm target, triple, flags
  local file=$1 snippet="" name="" flag="" line
  shift
  while IFS= read -r line; do
    case "$line" in
      "==="*" | "*)
        [ -n "$name" ] && compare "$@" "$name" "$snippet" "$flag"
        snippet=""; name="${line#=== }"; flag="${name##* | }"; name="${name% | *}" ;;
      "==="*)
        [ -n "$name" ] && compare "$@" "$name" "$snippet" "$flag"
        snippet=""; name="${line#=== }"; flag="" ;;
      *) snippet="$snippet$line
" ;;
    esac
  done < "$file"
  [ -n "$name" ] && compare "$@" "$name" "$snippet" "$flag"
  return 0
}

# Runs `compare` over each line of a file, leaving out the lines the
# machine's skip file names.
lines() { # file, arch, rsasm target, triple, flags
  local file=$1 skip="$here/$2-skip.txt" line
  shift
  while IFS= read -r line; do
    [ -z "$line" ] && continue
    case "$line" in \#*) continue ;; esac
    if [ -f "$skip" ] && grep -qxF -- "$line" "$skip"; then
      skipped=$((skipped + 1))
      continue
    fi
    compare "$@" "$line" "$(printf '%s\n' "$line" | tr ';' '\n')"
  done < "$file"
}

run_arch() { # arch, rsasm target, triple, mc-diff corpus, llvm-mc flags
  local arch=$1 mc="$root/tools/mc-diff/$4" before=$((pass + fail)) own left=$skipped
  set -- "$1" "$2" "$3" "${5-}"
  [ -f "$here/$arch.txt" ] && lines "$here/$arch.txt" "$@"
  [ -f "$here/$arch-programs.txt" ] && snippets "$here/$arch-programs.txt" "$@"
  [ -f "$here/$arch-dwarf.txt" ] && snippets "$here/$arch-dwarf.txt" "$@"
  own=$((pass + fail - before))
  # The ELF corpus for the same machine, which is written for llvm-mc too:
  # every instruction in it has to come out the same in a Mach-O object, and
  # every reference in it relocated as llvm-mc relocates it there.
  [ -f "$mc.txt" ] && lines "$mc.txt" "$@"
  [ -f "$mc-programs.txt" ] && snippets "$mc-programs.txt" "$@"
  echo "[$arch] $own cases, and $((pass + fail - before - own)) from tools/mc-diff$(
    [ "$skipped" -gt "$left" ] && echo ", $((skipped - left)) of it skipped")"
}

wanted="${*:-}"
while IFS='|' read -r arch target triple mc flags; do
  [ -z "$arch" ] && continue
  if [ -n "$wanted" ]; then
    case " $wanted " in *" $arch "*) ;; *) continue ;; esac
  fi
  run_arch "$arch" "$target" "$triple" "$mc" "${flags:-}"
done <<< "$ARCHES"

# One source per deployment triple. The command and unwind sections
# depend on the version and environment, even with identical instructions.
if [ -z "$wanted" ] || [[ " $wanted " == *" deployment "* ]]; then
  before=$((pass + fail))
  while IFS='|' read -r triple src; do
    case "$triple" in ""|\#*) continue ;; esac
    compare deployment "$triple" "$triple" "" "$triple" "${src//;/$'\n'}"
  done < "$here/deployment.txt"
  echo "[deployment] $((pass + fail - before)) cases"
fi

echo "--- $pass matched, $fail differed ($identical of the objects byte for byte)"
[ "$skipped" -gt 0 ] && echo "    $skipped shared cases skipped (.arch programs on ARM and lines in <arch>-skip.txt)"
[ "$fail" -eq 0 ]
