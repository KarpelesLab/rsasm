# Jaguar, PDP-11, SPC700, SWEET16, TR3200 and μnSP

Build with the default features or `--no-default-features --features retro`.
Select the processor with `-a` and write a [flat image](usage.md#flat-images)
with `-f bin` or `-f ihex`. Use [VOBJ](vobj.md) to link modules separately.
The assembler emits machine code. It does not add a ROM header, interpreter
or startup routine.

| Target | Also accepts | Instruction order | Default dialect |
|---|---|---|---|
| `jaguar-gpu` | `jagrisc`, `jaguar`, `jaggpu`, `tom` | Big-endian words | GAS |
| `jaguar-dsp` | `jagdsp`, `jerry` | Big-endian words | GAS |
| `pdp11` | `pdp-11` | Little-endian words | GAS |
| `spc700` | `spc-700` | Bytes, low byte first | 8-bit |
| `sweet16` | `sweet-16` | Bytes, low byte first | 8-bit |
| `tr3200` | | Little-endian doublewords | GAS |
| `unsp`, `unsp11` | `unsp1.0`, `unsp1.1` | Little-endian words | GAS |

Use a colon after labels. These targets accept hexadecimal numbers with
`0x` or `$` and comments starting with `;`. The GAS targets also accept
`//` comments and align instructions to their native word boundaries.
The [8-bit dialect](dialects.md#the-8-bit-dialect) provides `ORG` and
ca65-style byte selectors. For the Rust API, choose the target's
`default_dialect()` and set `with_relocatable(false)`.

## Atari Jaguar

Use `rsasm -a jaguar-gpu -f bin --hex example.s` with this program.

```asm
        movei #0x12345678,r1
loop:   subq #1,r1
        jr nz,loop
        nop
```

The first six bytes are `98 01 56 78 12 34`. The low halfword of
`MOVEI` precedes the high halfword. A quick count of 32 uses field
value zero. The indexed longword form `load (r14+3),r2` addresses
`r14 + 12` bytes. The index can also be a register. Registers run from
`r0` through `r31`.

`JR` reaches −16 through +15 words from the next instruction. `JUMP`
takes a parenthesized register. Both allow an optional condition such
as `nz`, `eq`, `cc`, `cs`, `nn`, `n_z` or a five-bit value. Write the
delay slot explicitly. The assembler leaves instruction scheduling to
the programmer. Select the GPU for pixel packing and phrase transfers,
or the DSP for modulo arithmetic, signed saturation and `MIRROR`.

See the [Jaguar Technical Reference Manual, revision 8](https://hillsoftware.com/files/atari/jaguar/jag_v8.pdf),
GPU and DSP instruction descriptions.

## DEC PDP-11

The `pdp11` target enables the PDP-11/40 integer instruction set, extended
integer instructions (EIS), stack floating-point instructions (FIS) and
the FP11 floating-point processor. Use `R0` to `R7`, with `SP` and `PC`
denoting R6 and R7. GAS syntax is the default. Select
[`-d macro11`](macro11.md) for DEC syntax, octal numbers, local symbol
blocks and MACRO-11 data directives.

```asm
        mov #4,r0
        mov #table,r1
loop:   add (r1)+,r2
        sob r0,loop
        rts pc
table:  .word 1,2,3,4
```

Use `(r1)`, `(r1)+`, `-(r1)` or `4(r1)` for memory. A leading `@` selects
deferred addressing. `#value` is immediate, `@#address` absolute, and a
bare label PC-relative. Each extension word uses the PC immediately after
that word. Branches count words and `SOB` counts backwards.
`DIV` and `ASHC` require an even register for the pair. The FIS operations
are `FADD`, `FSUB`, `FMUL` and `FDIV`, each with one CPU register.

### FP11 floating point

Use `SETF` or `SETD` for single or double precision, and `SETI` or `SETL`
for 16-bit or 32-bit integer conversions. The processor reads the mode
bits at run time. Paired spellings such as `ADDF` and `ADDD` encode the
same opcode. The assembler never inserts a mode change.

```asm
        setf
        ldf #1.5,ac0
        addf (r0)+,ac0
        stf ac0,ac5
        seti
        stcfi ac0,r1
```

In a two-operand instruction, the explicit accumulator field accepts
`AC0` through `AC3`. A floating-point source or destination can use any
of `AC0` through `AC5` or a memory address. Integer conversions, status
transfers and exponent operations use CPU registers or memory for the
integer operand. Write the accumulator first on stores and last on loads,
arithmetic and comparisons.

An immediate always occupies one word. For a floating-point source, a
decimal point or `^F` selects DEC floating-point notation. For example,
`#1.5`, `#^F1.5` and the raw word `#0x40c0` produce the same bytes. The
assembler rounds to the seven stored fraction bits in the high word.
The processor supplies zeros for the remaining words, including the low
word of a long integer immediate. Use a memory operand for full precision.

See DEC's [PDP-11/40 Processor Handbook](https://bitsavers.org/pdf/dec/pdp11/handbooks/PDP-11_40_Processor_Handbook_1972.pdf),
the [PDP-11/45 Handbook](https://bitsavers.trailing-edge.com/pdf/dec/pdp11/handbooks/PDP-1145_Handbook_1973.pdf)
§7.7 and the [PDP-11 Architecture Handbook](https://bitsavers.trailing-edge.com/pdf/dec/pdp11/handbooks/EB-23657-18_PDP-11_Architecture_Handbook_1983.pdf)
chapter 6.

## Sony SPC700

The [opcode example file](../tools/vasm-check/cases/spc700.s) shows all
256 encodings in numerical order. The assembler selects direct-page
addressing when the address fits and uses absolute addressing when
needed. Use `!` to force absolute addressing. `.p0` and `.p1` declare the
direct page at $0000 and $0100. They emit no instructions. Set the
processor's P flag separately with `CLRP` or `SETP`.

```asm
        mov a,#$42
        mov !$0010,a
        mov a,[$20+x]
        set1 $24.7
        bbs $24.7,done
        or1 c,/$1234.3
done:   ret
```

The bit number can be a named constant. For example, with `.equ pin,2`,
`set1 $24.pin` sets bit 2 of direct-page byte $24.
Carry operations pack the bit number into the top three bits of a
16-bit field. Direct-page bit branches pack it into the opcode.
`TCALL` takes an index from 0 to 15. `PCALL` takes the low byte of
an address in page $FF. See the [SPC700 instruction set](https://snes.nesdev.org/wiki/SPC-700_instruction_set).

## Apple II SWEET16

Use register numbers 0 through 15, optionally prefixed by `R`. `@`
selects the indirect forms. Branches and `BS` take a destination label.
The signed byte displacement counts from the following instruction.

```asm
        set r1,$1234
        ld @r1
        st r2
        rtn
```

See [Wozniak's SWEET16 description](https://downloads.reactivemicro.com/Apple%20II%20Items/Documentation/Books/The%20Woz%20Wonderbook%20-%201977.pdf#page=108).
The resulting bytes are for the SWEET16 interpreter.

## Trillek TR3200

Prefix registers with `%`. R11 through R15 have the aliases `%y`, `%bp`,
`%sp`, `%ia` and `%flags`. Source literals use the signed inline form
when they fit 14, 18 or 22 bits in a three-, two- or one-operand
instruction. Larger literals use a second 32-bit word. Stores list
the data register last.

```asm
        mov %r0,0x12345678
        store %bp,4,%r0
        load %r1,%bp,4
        rjmp done
        sleep
done:   ret
```

Jump operands are byte addresses. Inline jump literals count doublewords.
`RJMP` and `RCALL` use the PC after the complete instruction, including
an extended literal. See the [TR3200 specification](https://github.com/trillek-team/trillek-computer/blob/master/cpu/TR3200.md)
for the P1, P2, P3 and NP field diagrams.

## SunPlus μnSP

ISA 1.0 and 1.1 share the instruction formats used here. Use mnemonic
syntax, such as `ld r1,#7`, and the registers `sp`, `r1` through `r4`,
`bp`, `sr` and `pc`. Both brackets and parentheses denote memory.
`ds:` selects segmented indirect access.

```asm
        push r1-r2,[sp]
        ld r1,[bp+3]
        ld r2,ds:[r1++]
        add r1,r2 lsl 2
        pop r1,r2,[sp]
        retf
```

CPU addresses count 16-bit words. For an instruction operand such as
`goto table+1`, rsasm converts the label to a word address before
adding one. Generic data directives, section positions and `--base`
still use byte offsets. Relative branches reach 63 words in either
direction. A leading `l` permits a longer sequence when needed, e.g.
`ljne target` uses an inverted branch over a two-word `goto`.
The target does not implement 1.2 and later extensions or the
assignment-style vendor syntax.

The [architecture notes](https://github.com/MooglyGuy/unsp#μnsp-architecture)
and [MAME's μnSP decoder](https://github.com/mamedev/mame/tree/master/src/devices/cpu/unsp)
provide public descriptions of the formats. The `BREAK` encoding
`0xf160` follows the decoder and the [μnSP language specification](https://github.com/SamuelWAnderson45/ghidra-unSP/blob/HEAD/data/languages/unsp.slaspec).
vasm 2.0f emits `0xf150`. This difference has no hardware confirmation.
