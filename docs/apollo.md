# Apollo AC68080

[Classic processor variants](classic-variants.md) · [Architecture overview](architectures.md)

Use `-a 68080` (also `ac68080` or `apollo68080`). These targets default to
Motorola syntax. Indent instructions and put labels in the first column.
GNU syntax (`-d gas`) prefixes registers with `%`.

The reference here is Apollo's [68080 Programmer's Reference Manual](http://www.apollo-core.com/documentation/AC68080PRM.pdf),
December 2026 edition. Its instruction set varies by FPGA core revision.
Check the core in use before relying on a recent addition.

## Control registers and prefetch

The regular 68060 `MOVEC` controls, including `PCR` at `$808`, remain
available. On the 68080 the following selectors also have names.

| Register | Selector | Purpose |
|---|---|---|
| `CCC` | `$809` | Cycle count |
| `IEP1`, `IEP2` | `$80A`, `$80B` | Instructions executed in each pipe |
| `IEP3` | `$00C` | Third pipe on recent cores, `STH` on earlier ones |
| `ACC0`, `ACC1` | `$81C`, `$81D` | MAC accumulators, **cleared on read** |
| `BPC`, `BPW` | `$80C`, `$80D` | Correct and incorrect branch predictions |
| `DCH`, `DCM` | `$80E`, `$80F` | Data cache hits and misses |
| `STR`, `STC`, `STH`, `STB`, `MWR` | `$00A` through `$00E` | Earlier stall and write counters |

The manual marks the last three rows as legacy counters. Reading a
control register is allowed in user mode on the 68080. Writing requires
supervisor mode. `MOVEC` takes a D or A register and a control register,
in either order.

```asm
        movec ccc,d0
        touch 8(a1,d2.l)
        movec ccc,d1
        sub.l d0,d1
```

`TOUCH` preloads the cache line containing the address. Page 48 mentions
full extensions in the description but specifies a brief extension
without a multiplier in the encoding. rsasm accepts the latter, with
an A base register, a word or long index and a signed byte displacement.

## B registers

The eight B registers hold addresses. Use `MOVEA.L` or `MOVE.L` to load a
B register from memory, a data register or an immediate. Use `LEA (Bn),An`
to copy it to a regular address register. There is no direct B-to-B copy.

```asm
        movea.l #$2000,b2
        lea     8(a0),b3
        load.q  (b2)+,e8
        paddw   4(b3,d1.w*2),e8,e9
        store.q e9,-(b2)
        lea     (b2),a1
```

AMMX memory operands can use a B register wherever they can use an A base
register. This includes the indexed and updating forms. The AMMX address
bit changes only the base. Use an ordinary D or A register as the index.
Predecrement with a B base follows the manual's addressing table on page
50 even though vasm 2.0f rejects it.

### Earlier B-register encodings

Use `-a 68080,legacy-b` for additional encodings from vasm 2.0f. Page 7 of
the current manual lists fewer B-register operations, so confirm which
ones your FPGA supports. These forms use their own register fields.

```asm
        .arch 68080,legacy-b
        adda.l  b3,a5
        suba.l  (a2),b3
        cmpa.l  b7,b3
        andn.w  (b1)+,d0
        sub.l   4(b3,d1.w*2),a2
        .arch 68080,no-legacy-b
```

The option enables `ADDA.L`, `SUBA.L` and `CMPA.L` with a B register.
It also enables B memory bases on `ABS`, `MIN`, `MAX`, `ANDN`, `ADD`,
`SUB`, `CMP`, `AND`, `OR`, `EOR`, `MOVES` and `MOVEX`. Use indirect,
postincrement, displacement or indexed addressing with a B base.
These forms take D, A and B registers. The separate `ANDN` instruction
with ordinary registers and memory is available on the base target too.

## AMMX registers and groups

AMMX treats D0–D7 and E0–E23 as 32 quadword registers. A `.w` immediate
is a 16-bit word repeated four times. The default immediate takes the
entire 64 bits. The [AMMX encoder](../src/arch/m68k/apollo/ammx.rs)
lists the supported mnemonics.

```asm
        bflyw.w    #$0101,e8,e0:e1
        unpack1632 (b1)+,e2:e3
        transhi    e0-e3,e4:e5
        translo    e0-e3,e6:e7
        minterm    e4-e7,d0
        pnot       d0,d1
        storem3    d1,#2,(b2)
```

* `BFLYB` and `BFLYW` produce a sum and a difference. They and
  `UNPACK1632` require a consecutive pair starting at an even register.
* `TRANSHI` and `TRANSLO` read four consecutive registers starting at a
  multiple of four. Each writes an even-aligned pair. A range like
  `E8-E11` or its starting register `E8` identifies the group.
* The older `TRANSILO` spelling from vasm 2.0f uses the same groups
  as `TRANSLO` and sets bit 12 in the extension word.
* Use the four-register range for `MINTERM` to have the assembler check
  group size and alignment. The earlier single-register spelling remains
  available to encode a raw source field.
* `PMUL88` keeps bits 23–8 of each word product. `PCMPGEB` and `PCMPGEW`
  perform signed packed comparisons. `PNOT src,dst` is the manual's
  shorthand for `PEOR.W #-1,src,dst`.
* `STOREM3` accepts a mask mode of `#0`, `#1`, `#2` or `#3`. They select
  a long with bit 31 set, a nonzero byte, a word other than `$F81F`, or
  a word with bit 15 clear. The register spelling used by vasm is accepted
  too, so `D2` in that position encodes mode 2.

## Texture access

The linear forms read or write one byte. The first A register points to
the array. The other two hold X and Y in 16.16 fixed point. The D or E
register after `*` gives the row width in bytes. These forms require core
12540 or newer. B registers cannot supply texture coordinates or the base.

```asm
        tex (a0,a1,a2*d3),d4
        rex d4,(a0,a1,a2*d3)
```

The older texture forms wrap the coordinates within a square. Use
`TEX8`, `TEX16` or `TEX24` with a side length of 64, 128, 256 or 512.
The packed format uses the fixed `*D0` spelling and DXT1 source data.

```asm
        tex8.512  (a0,(a1,a2)),d3
        tex16.256 (a0,(a1,a2)),d3
        tex24.64  (a0,(a1,a2))*d0,d3
```

In the five-operand spelling, `TEX.W A0,A1,A2,#256,D3` selects a 256 by
256 texture. Zero selects 64 by 64 for compatibility with vasm. vasm
2.0f ignores the size operand, so rsasm uses the size bits from page 83.
The manual notes that support for these older forms varies by core.

## Scalar register banking

Use E0–E23 directly on moves, immediate arithmetic and logic, tests, bit
operations, shifts, rotates, extensions, `SWAP`, `Scc` and `DBcc`. The
assembler generates the BANK prefix. Bit-field operations `BFSET`, `BFCLR`,
`BFCHG` and `BFTST` can use an E register for the field. Their variable
offset and width still use ordinary D registers.

```asm
        moveq #7,e8
again:  bfset e17{d0:4}
        roxl.l #4,e17
        dbra e8,again
```

Page 14 specifies that single-register instructions and loop counters
read the destination bank. rsasm sets both banks to the same value as
directed. vasm 2.0f sets only the source bank on these forms.

Check the FPGA revision when using E registers. Page 4 warns about
banking on `MOVEX`, `ADD`, `SUB`, `CMP`, `AND` and `OR`. rsasm retains
these encodings for compatibility. Page 14 also reserves BANK fields
for extended memory addressing. The manual says that the hardware has
yet to implement these fields.

### Integer three-operand shorthand

On a 68080, rsasm accepts a separate result for `ADD`, `SUB`, `AND`, `OR`,
`EOR`, their immediate and quick forms, `BCHG`, `BSET`, `BCLR`, arithmetic
and logical shifts, and `ROL` and `ROR`. The first operand is a D or E
register or an immediate, subject to the instruction’s usual limits.
The second operand and the result must be D or E registers.

```asm
        add.l #120,d1,d2   ; move.l #120,d2 then add.l d1,d2
        sub.w d0,d1,d2     ; move.l d1,d2 then sub.w d0,d2
        lsl.l #4,e0,e8     ; move.l e0,e8 then lsl.l #4,e8
```

The assembler emits a `MOVE.L` and the operation, with the condition codes
of that sequence. Byte and word results retain the high bits from the
second operand. The core can fuse some pairs as described on pages 4
and 103. Hardware fusion depends on the operands and core revision.
The separate integer result field in BANK remains unimplemented in the
hardware described by the manual.

When the second operand is already the destination, rsasm emits just
the operation. Reusing the first register as the destination would
overwrite an input, so rsasm rejects that case except when a longword
`ADD`, `AND`, `OR` or `EOR` can exchange its inputs.

### Core 12898 register fields

For the direct E register fields in `MOVE` and `MOVEX` on pages 27 and 40,
select `-a 68080,nea` or `.arch 68080,nea`. The `nea` option refers to the
manual’s `<nea>` addressing format. Its `MOVE` encoding is marked as
unvalidated. The default preserves the older BANK encodings used by
vasm 2.0f. Moves involving B registers, address register destinations
and special register transfers keep their original encodings.

```asm
        .arch 68080,nea
        move.l  e10,e3
        movex.w (a1),e3
        .arch 68080,no-nea
```

## Branches and loops

A 68080 short branch can reach an even displacement from −256 through
+254 bytes. The two exceptions are 0 and −130, reserved for the word and
long escapes. `BRA`, `BSR` and conditional branches accept `.s`, `.b`,
`.s+`, `.s2` or `.b2` to force this encoding. An unsized Motorola branch
to a local label also considers it during relaxation. For a target outside
the object file, the standard PC8 relocation only has the normal signed
byte range.

Use `DBcc.L` or `FDBcc.L` to count down a 32-bit register. The encoded
displacement is still a word, with bit zero set to select the long
counter. `DBRA` and `FDBRA` are aliases for the always-count forms.
Integer loops may use a D or E register. Floating-point loops use a D
register.

```asm
        move.l  #99999,e3
copy:   move.l  (a0)+,(a1)+
        beq.s2  done
        dbra.l  e3,copy
done:   rts
```

## Long multiply and divide

On core 12898, `MULS.L`, `MULU.L`, `DIVS.L`, `DIVU.L`, `DIVSL.L` and
`DIVUL.L` use extension-word fields to reach E registers directly.
A multiply can write a 64-bit product to a high and low pair. A divide
can keep the remainder in the first register and write the quotient to
the second. With a pair, `DIVS.L` and `DIVU.L` take a 64-bit dividend,
while `DIVSL.L` and `DIVUL.L` take a 32-bit dividend.

```asm
        muls.l  e9,e18:e3
        divu.l  d1,d2:e3
        divsl.l e10,e9:e19
```

The diagram on page 45 repeats the divide opcode from page 22. rsasm
uses `$4C00` for multiply and `$4C40` for divide, following the stated
68020 compatibility when the extra register fields are zero.

## Multiply and accumulate

On core 12898 and newer, `MAAC` and `MSAC` add or subtract a signed
32-by-32 product in one accumulator. A double update uses both `ACC0`
and `ACC1`. `MAAAC` adds to both, `MASAC` adds to the first and subtracts
from the second, and `MSSAC` subtracts from both. Append `<<` or `>>`
to the second multiplier to shift the product one bit left or right.
Reading the accumulator with `MOVEC` clears it.

```asm
        maac  (a0)+,e10,acc0
        masac (a1)+,d2<<,acc0,acc1
        msac  d0,e17>>,acc1
        movec acc0,d4
        movec acc1,d5
```

## Data transfers on newer cores

The following examples use the encodings for core 12898. In these
instructions the extension word selects E registers directly. The
effective address still uses ordinary A registers as bases.

```asm
        moveh   d3,(a1)+
        movs.b  (a0)+,e7
        movz.w  e9,e17
        move2.w (a0),d2:d3
        move2.l e17:e9,8(a2)
        movz2.b (a0)+,d4:d5
```

* `MOVEH` reads or writes bits 31–16 of a data register.
* `MOVS.B/W` sign-extends a value and `MOVZ.B/W` zero-extends it.
  Spell the original 68k address-space transfer as `MOVES` on this CPU.
* `MOVE2.B/W/L` moves two elements between memory and a D or E register
  pair. The registers may be nonconsecutive. `MOVZ2.B/W` loads and
  zero-extends two elements into D registers.
* vasm 2.0f uses the older line-A encodings for `MOVS` and `MOVZ` and
  the earlier `MOVE2` layout from page 31. rsasm uses the revisions on
  pages 42–43 and 30 respectively.

## Block transfers

The core 12898 encodings on pages 18 and 32–36 support memory blocks
of 8, 16 or 32 bytes. The manual marks some of these instructions as
unvalidated, including the clears. Check support on the target core.

```asm
        clr8      (a1)+
        move16    32(a0),48(a1)
        move8bm   (a0)+,(a1)+
        move16cwm d3,(a0),(a1)
```

* `CLR8`, `CLR16` and `CLR32` clear a block of memory.
* `MOVE8`, `MOVE16` and `MOVE32` copy a block. `MOVE16` retains the 68040
  encoding for the original addressing modes.
* Add `BM` to skip zero bytes or `WM` to skip words equal to `$F81F`.
* `MOVE16C`, `MOVE16CBM` and `MOVE16CWM` use the low four bits of a
  D or E register for the byte count. Neither memory operand can
  auto-increment or auto-decrement. The `MOV16C` spellings also work.

## Floating-point conversions

`FMOVE` supports double and Apollo extended formats with a data register.
In `FMOVE.X FP1,E2`, the second operand is a floating-point register.
When both operands are E registers, use `FLOADI` or `FSTOREI` to choose
the direction of a conversion. `FLOADI` reads data into a floating-point
register. `FSTOREI` converts a floating-point register to data.

```asm
        floadi.w   e2,e3
        fadd.x     fp1,e3,e12
        fstorei.d  e12,e4
        fmoverz.w  e12,(a0)+
        fmoveurz.l e12,d3
```

`FMOVERZ` and `FMOVEURZ` convert to signed and unsigned integers with
rounding toward zero. Use a byte, word or long destination in a data
register or writable memory. These operations require a V4 core. The
extended floating-point representation also differs between V2 and V4.

### Experimental ApolloFPU encodings

**The manual warns that these opcodes can cause a Line-F exception.**
Use `-a 68080,apollo-fpu` only for the experimental coprocessor ID 6
format on pages 92–100. The default target uses the normal floating-point
instructions and BANK. Use `.arch 68080,no-apollo-fpu` to switch back.

The option selects ID 6 for three-operand `FADD`, `FSUB`, `FMUL` and
`FDIV` and two-operand `FSQRT`, `FNEG`, `FABS` and `FCMP`. Omit the
size or use `.x` to read an FP or E register as a floating-point value.
Use `.l`, `.s` or `.d` for a long integer, single or double source in a
D or E register, memory or an immediate. Memory operands support A or B
base registers. Binary inputs after the source and all results must be
FP or E registers.

```asm
        .arch 68080,apollo-fpu
        fadd   fp1,fp2,fp3
        fmul.d (b2)+,fp1,e11
        fneg.l d1,fp0
        .arch 68080,no-apollo-fpu
```
