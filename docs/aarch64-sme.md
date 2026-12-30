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

`zero {za}` clears the entire array. For a subset, list tiles, for example `zero {za0.s, za3.s}`. Each bit in the encoding
selects one doubleword tile. The interleaved halfword tile `za1.h` selects
tiles 1, 3, 5 and 7, giving mask `0xaa`. A list can mix widths.
For example, `zero {za0.h, za7.d}` combines `0x55` and `0x80`. An empty
list selects no tiles.
`zero {zt0}` clears the separate SME2 lookup table.

## Tile arithmetic and transfers

```asm
.arch armv9-a+sme
smstart
ptrue p0.s
zero {za0.s}
fmopa za0.s, p0/m, p0/m, z0.s, z1.s
mov z2.s, p0/m, za0h.s[w12, 3]
st1w {za0v.s[w12, 0]}, p0, [x0, x1, lsl #2]
smstop
```

`addha`, `addva` and the outer products take two merging predicates
in `p0` through `p7`. Operand widths select the instruction and its
extension. For example, `smopa` with two byte vectors accumulates into a
word tile under SME. Two halfword vectors require `+sme2` for a word tile
or `+sme-i16i64` for a doubleword tile.

Use `h` or `v` after the tile number for horizontal or vertical slices.
`mova` (also spelled `mov`) transfers one slice to or from a vector.
The offset in brackets counts elements within 128 bits. For `.s` the
tile number and offset each range from 0 through 3. For `.q` the tile
number can reach 15 and the offset must be zero. The index register
is `w12` through `w15`.

`ld1b` through `ld1q` and `st1b` through `st1q` scale the address index
by element width. Array-vector `ldr` and `str` share a single four-bit
offset between both operands, as in `ldr za[w13, 9], [x1, #9, mul vl]`.
The SME2 table uses `ldr zt0, [x1]` or `str zt0, [x1]`.

See Arm's [A64 instruction set architecture, DDI 0602](https://developer.arm.com/documentation/ddi0602/latest/)
for the encodings and feature requirements.
