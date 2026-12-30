# AArch64 streaming and matrix instructions

[Architectures](architectures.md) · [Limitations](limitations.md)

Use `.arch` or `-march=` to check the selected extension. A register name
alone does not determine the extension. For example, `psel` requires SME or
SVE2.1, while `pext` requires SME2 or SVE2.1.

## Predicates and counters

```asm
.arch armv9-a+sme2
smstart
whilelo pn8.s, x0, x1, vlx2
pext {p0.s, p1.s}, pn8[0]
psel pn9, pn8, p0.s[w12, 3]
cntp x2, pn9.s, vlx2
smstop
```

- `whilege`, `whilegt`, `whilehi`, `whilehs`, `whilele`, `whilelo`, `whilels`
  and `whilelt` take a counter from `pn8` through `pn15` with `vlx2` or `vlx4`,
  or an even-aligned predicate pair without a multiplier.
- `pext` extracts one predicate at index 0–3 or a consecutive pair at
  index 0–1. A pair may start at `p15` and wrap to `p0`.
- `psel` accepts either predicate spelling for each of its first two
  operands. The indexed source uses `p0` through `p15` and `w12` through
  `w15`. The offset selects one element in 128 bits.
- `ptrue` takes `pn8` through `pn15`. The `pfalse`, `mov`, `ldr`, `str` and
  `cntp` counter forms can use all 16 registers.

## Clearing state

`zero {za}` clears the entire array. For a subset, list tiles of a single
element width, for example `zero {za0.s, za3.s}`. Each bit in the encoding
selects one doubleword tile. The interleaved halfword tile `za1.h` selects
tiles 1, 3, 5 and 7, giving mask `0xaa`. An empty list selects no tiles.
`zero {zt0}` clears the separate SME2 lookup table.

See Arm's [A64 instruction set architecture, DDI 0602](https://developer.arm.com/documentation/ddi0602/latest/)
for the encodings and feature requirements.
