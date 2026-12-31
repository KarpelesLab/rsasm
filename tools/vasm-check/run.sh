#!/bin/bash
# Compare complete flat images using the checksum-pinned vasm 2.0f.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
refs=${RSASM_ORACLES:-$root/target/oracles}/bin
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if [[ ! -f Cargo.toml && -z "${RSASM:-}" ]]; then
  # Use the packaged CLI when running from a release archive.
  RSASM="$root/bin/rsasm"
  if [[ ! -x "$RSASM" && -x "$RSASM.exe" ]]; then RSASM=$RSASM.exe; fi
fi
if [ -z "${RSASM:-}" ]; then
  cargo build --quiet --all-features --bin rsasm --message-format=json > "$tmp/build.json"
  RSASM=$(python3 -c 'import json,sys
for line in sys.stdin:
    obj=json.loads(line)
    if obj.get("executable"): print(obj["executable"])' < "$tmp/build.json")
fi
cases=tools/vasm-check/cases
if [ "$#" = 0 ]; then
  for f in "$cases"/*.args; do set -- "$@" "$(basename "$f" .args)"; done
  while read -r -a models; do
    for model in "${models[@]}"; do set -- "$@" "common-mcf$model"; done
  done < tools/vasm-check/coldfire.txt
fi
for case_name in "$@"; do
  arch=$case_name
  base=$cases/$arch
  if [[ $arch == common-mcf5* || ($arch == mcf5* && ! -f $base.args) ]]; then
    arch=${arch#common-}
    # Check the common ISA on each part. The cfv2..cfv4e fixtures exercise
    # the differences between generations and optional execution units.
    base=$cases/cfv2
    args=(m68k mot -no-opt "-m${arch#mcf}")
  else
    read -r -a args < "$base.args"
  fi
  exe=$refs/vasm${args[0]}_${args[1]}
  opts=()
  if [ -f "$base.opts" ]; then read -r -a opts < "$base.opts"; fi
  source=$base.s
  if [ -f "$base.rsasm.s" ]; then source=$base.rsasm.s; fi
  echo "Checking $arch ($(basename "$base").s) against $(basename "$exe")"
  "$exe" -quiet -Fbin "${args[@]:2}" -o "$tmp/$case_name.ref" "$base.s"
  "$RSASM" -a "$arch" -f bin "${opts[@]}" -o "$tmp/$case_name.bin" "$source"
  test -s "$tmp/$case_name.ref"
  cmp "$tmp/$case_name.ref" "$tmp/$case_name.bin"
done
echo "Matched $# non-empty images"
