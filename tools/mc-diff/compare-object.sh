# Shared by mc-diff and xas-diff. The callers put both objects, stderr
# logs and the source in a fresh directory. Keep the canonical output in
# files. A single range test can produce several megabytes of hex, and
# shell pattern removal on a string that large is extremely expensive.
compare_elf_objects() { # dir, arch, case name, reference status, rsasm status, canon flags...
  local d=$1 arch=$2 name=$3 ref=$4 ours=$5 ok=false
  shift 5
  if [[ $name == "refused: "* ]]; then
    # A missing tool, panic or crash is never an expected refusal.
    if [ "$ref" = 1 ] && [ "$ours" = 1 ]; then ok=true; fi
  elif [ "$ref" = 0 ] && [ "$ours" = 0 ] && [ -s "$d/ref.o" ] && [ -s "$d/rs.o" ]; then
    if cmp -s "$d/ref.o" "$d/rs.o"; then
      ok=true
    elif "$root/tools/mc-diff/canon.sh" "$@" "$d/ref.o" > "$d/ref.txt" &&
         "$root/tools/mc-diff/canon.sh" "$@" "$d/rs.o" > "$d/rs.txt" &&
         [ -s "$d/ref.txt" ] && cmp -s "$d/ref.txt" "$d/rs.txt"; then
      ok=true
    fi
  fi
  if [ "$ok" = true ]; then
    pass=$((pass + 1))
  else
    fail=$((fail + 1))
    echo "### [$arch] $name (object)"
    sed 's/^/    |/' "$d/in.s"
    if [ -s "$d/ref.txt" ] && [ -s "$d/rs.txt" ]; then
      diff "$d/ref.txt" "$d/rs.txt" | cut -c1-300 | sed -n 's/^< /  reference: /p; s/^> /  rsasm:     /p'
    else
      echo "  reference exit $ref: $(head -3 "$d/ref.log" | tr '\n' ' ')"
      echo "  rsasm exit $ours: $(head -3 "$d/rs.log" | tr '\n' ' ')"
    fi
  fi
  rm -rf "$d"
}
