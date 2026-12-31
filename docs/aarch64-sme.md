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

## Vector groups

Use a range or an explicit list for two or four consecutive Z registers.
For these loads, stores and selects, the first register number must be a multiple of the group size. SME2 also
allows strided loads and stores. The stride is eight for pairs and four
for groups of four, and the entire group must fit within Z0–Z15 or Z16–Z31.

```asm
.arch armv9-a+sme2
ld1b {z30.b-z31.b}, pn8/z, [sp, #-16, mul vl]
ldnt1w {z7.s, z15.s}, pn11/z, [x2, x4, lsl #2]
st1h {z19.h, z23.h, z27.h, z31.h}, pn10, [sp, x30, lsl #1]
sel {z28.d-z31.d}, pn15, {z4.d-z7.d}, {z16.d-z19.d}
```

A vector-length offset counts vectors and must be a whole number of groups
from −8 through 7. Loads take a zeroing counter and stores a bare counter,
both from `pn8` through `pn15`. Consecutive loads and stores are also
available with `+sve2p1`.

With `+sve-aes2`, `aese`, `aesd`, `aesemc` and `aesdimc` take two identical
byte-vector lists and one indexed quadword. The index is 0–3. `pmlal`
and `pmull` take a quadword destination pair and two doubleword sources.

## Moving and clearing groups

```asm
.arch armv9-a+sme2p1
mov za.d[w8, 7, vgx4], {z28.d-z31.d}
mova {z4.s,z5.s}, za.s[w11,3]
mov za1v.h[w14,4:7], {z8.h-z11.h}
movaz {z12.d-z15.d}, za7h.d[w15,0:3]
zero za.d[w9,4:7,vgx2]
```

Array groups use `w8` through `w11` and a 0–7 offset. The multiplier
is optional when the Z list supplies it. Tile groups use `w12` through
`w15` and a range of two or four aligned offsets. `movaz` reads a slice
or group and clears the source. For a single doubleword slice both
offsets 0 and 1 are valid. The Arm encoding names the offset bit `o1`.

SME2.1 `zero` takes a doubleword array operand. Without a multiplier,
a range of two or four offsets must stay within 0–15. With `vgx2` or
`vgx4`, use a single offset or a range within 0–7.

## ZT0 and lookup tables

`movt` with an X register names a byte offset in steps of eight through
56. With `+sme-lutv2` a Z source uses a vector-length offset of 0–3.
`luti2` and `luti4` accept indexed Z sources. The larger the destination
group, the fewer indices are available. SME2.1 adds strided results and
SME2.3 adds `luti6`.

```asm
.arch armv9-a+sme2p3+sme-lutv2
movt zt0[56], x30
movt zt0[3, mul vl], z31
luti2 z17.s, zt0, z25[15]
luti4 {z7.b,z15.b}, zt0, z31[3]
luti4 {z0.b-z3.b}, zt0, {z30-z31}
luti6 {z28.b-z31.b}, zt0, {z7-z9}
luti6 {z0.h-z3.h}, {z31.h,z0.h}, {z31,z0}[1]
```

## Arithmetic on groups and arrays

```asm
.arch armv9-a+sme2
add {z28.s-z31.s}, {z28.s-z31.s}, z15.s
fmla za.s[w11,7,vgx2], {z30.s,z31.s}, z15.s[3]
sdot za.s[w11,7,vgx4], {z28.b-z31.b}, z15.b[3]
smlal za.s[w10,6:7], z31.h, z15.h[7]
usmlall za.s[w11,12:15], z31.b, z15.b[15]
sqrshr z31.b, {z28.s-z31.s}, #32
```

For destructive vector operations, repeat the destination group as
the first source. Array accumulators use W8–W11. A range of offsets
starts on a multiple of its width. The source list usually implies
`vgx2` or `vgx4`. An exception is `fvdotb` and `fvdott`, where two
source vectors update four accumulator vectors, so write `vgx4`.

The register constraints depend on the source form. A consecutive list
in an unindexed multiply can start at Z31 and wrap to Z0. Indexed
multiplies require an aligned group and select a lane in Z0–Z15.
The shift limit also depends on the form. For example, `sqrshr`
narrowing four word vectors to bytes takes 1–32, while `sqrshrn`
narrowing two word vectors to halfwords takes 1–16.

The instruction and element widths together select the required features.
For example, double-precision `fmla` into ZA needs `+sme-f64f64`. The
`usmlall` encoding always takes byte inputs and a word accumulator
(Arm DDI 0602, USMLALL). The shared integer qualifiers in the binutils
2.47 table also list a doubleword variant that has no such encoding.

## Outer products with MOP4 and TMOP

```asm
.arch armv9-a+sme2+sme-mop4+sme-tmop
bfmop4a za3.s, {z14.h-z15.h}, {z30.h-z31.h}
smop4s za3.s, z14.b, z30.b
bftmopa za3.s, {z30.h,z31.h}, z31.h, z31[3]
ftmopa za0.s, {z2.s,z3.s}, z4.s, z20[0]
```

MOP4 operands use even register numbers for both single registers
and pairs. The first operand group uses Z0–Z15 and the second Z16–Z31.
TMOP takes an aligned pair, one vector and a control segment. Choose
a control register from Z20–Z23 or Z28–Z31 with an index from 0 to 3.

## MOVPRFX

```asm
.arch armv8-a+sve
movprfx z0, z1
add z0.d, p0/m, z0.d, z2.d
movprfx z3.s, p1/z, z4.s
fcvt z3.h, p1/m, z5.s
```

The instruction at PC+4 must support the prefix and write the same Z
register. No other source can overlap that register, including a scalar
SIMD register with the same number. A predicated prefix also needs the
same governing predicate and effective element size. The conversion
above uses a word prefix because the input is wider than the result.

Arm defines other pairings as unpredictable. rsasm issues a warning
and preserves the requested bytes. This check runs after layout, so
switching sections and back is fine, while padding between the two
instructions breaks the pair. It checks prefixes written with `.inst`
as well as `movprfx`. A prefix at the end of a section also warns.
