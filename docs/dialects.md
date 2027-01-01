# Dialects

[Documentation](README.md) · [Project overview](../README.md)

Source syntax is chosen with `-d`, or defaults to what each architecture's
source is normally written in.

| Dialect | Looks like | Default for |
|---|---|---|
| `gas` | `.byte 1`, `# comment`, `0x10` | most targets |
| `motorola` | `dc.b 1`, `; comment`, `$10`, `%1010` | m68k |
| `renesas` | `DB 'A',1`, `; comment`, `10H` | 78K0 |
| `ccrl` | `.DB "A",1`, `$IF`, `0x10` or `10H` (Renesas CC-RL) | — |
| `ccrh` | `.dw #label`, `$IF`, `0x10` (Renesas CC-RH) | — |
| `ccrx` | `.SECTION P,CODE`, `.LWORD 10H`, `#1:8` (Renesas CC-RX) | — |
| [`macro11`](macro11.md) | `10$: MOV #^D10,%0`, `.RAD50 /ABC/` | — |
| [`avrasm2`](avr.md#avrasm2) | `.device ATmega328P`, `.cseg`, `.db $42`, `rjmp PC` | — |
| `8bit` | `lda #$12`, `ld a,(ix+5)`, `MVI A,12H`, `SETB P1.3`, `DB 1`, `; comment` | 6502, Z80, 8080, 8051/8052, Motorola 8-bit families, SPC700 and SWEET16 |
| `nasm` | `db 1`, `; comment`, `mov eax, [rel x]`, `%macro`, `0FFh` | — |

## GNU as

GAS expressions follow the [GNU assembler operator table](https://sourceware.org/binutils/docs/as/Infix-Ops.html).
Shifts bind as tightly as multiplication. Bitwise operations bind more
tightly than addition and subtraction. Comparisons come after addition.
For example, `.long 1<<4-1` emits 15. Use parentheses to make the intended
order portable across dialects.

[Conditional assembly](https://sourceware.org/binutils/docs/as/If.html)
uses `.if`, optional `.elseif` and `.else` branches, and `.endif`. The
`.elsec` and `.endc` spellings also work. The opening tests include

- `.ifeq`, `.ifne`, `.ifgt`, `.ifge`, `.iflt` and `.ifle` to compare an
  absolute expression with zero
- `.ifdef`, `.ifndef` and `.ifnotdef` to check for a definition so far
- `.ifb` and `.ifnb` to test whether a macro argument is blank
- `.ifc` and `.ifnc` to compare text case-sensitively. Use single quotes
  around text containing commas or spaces.
- `.ifeqs` and `.ifnes` to compare double-quoted strings after decoding
  escapes. For example, `.ifeqs "\141","a"` is true.

[Macros](https://sourceware.org/binutils/docs/as/Macro.html) accept
comma-separated or space-separated parameters and arguments. In
`.macro emit x=1, y=2`, a call `emit ,7` leaves `x` at its default
and sets `y` to 7. The equivalent named call is `emit y=7`. Use
`:req` to require a nonblank value and `:vararg` on the last parameter
to collect the rest of the line. Double quotes group arguments with
commas or spaces and are removed during substitution. Reference a parameter
as `\x` or `&x&`. Use `\x\()_suffix` to append text to its value.
The zero-based counters `\@` and `\+` count all macro invocations and
calls to the current definition, respectively.
[`.purgem foo,bar`](https://sourceware.org/binutils/docs/as/Purgem.html)
removes both definitions so you can reuse their names. Macro names are
case-insensitive. An unknown name warns and leaves the rest of the list
in effect.

[`.altmacro`](https://sourceware.org/binutils/docs/as/Altmacro.html)
changes the syntax of subsequent calls until `.noaltmacro`. Pass
`--alternate` to start in this mode from the first line. Arguments
are positional, so `x=3` is literal text. Bare parameter names expand in
the body, and `&` separates a name from text to append. Within a macro,
`LOCAL` creates fresh names on each call.

```asm
.altmacro
.macro emit prefix, n
  LOCAL start
start:
  prefix&_size = n
  .byte prefix&_size
.endm
emit first, %(2+3)
emit second, %7
.noaltmacro
```

The example emits bytes 5 and 7. The `%` prefix converts an absolute
expression to decimal text. Single or double quotes pass a quoted string.
Angle brackets group text without adding quotes and can nest. Use `!`
to escape one character, as in `<a!>b!!>` for `a>b!`.

Repeat blocks end with `.endr`. The count for `.rept` is an absolute
expression. Use `.irp name, values` to iterate over macro arguments or
`.irpc name, text` to visit characters. The latter skips whitespace
outside double quotes. An omitted list supplies one empty value. Each
block has a zero-based `\+` counter. To refer to an inner repeat's
counter from a counted `.rept`, escape it as `\\+`.

An immediate test such as `.if end-start > 16` can use an earlier label
difference when the intervening bytes have a fixed length. Alignment,
a variable-length branch or an unresolved count can leave that distance
unknown until layout.

The directives `.warning` and `.error` take an optional double-quoted
message. Use `.fail n` for a numbered error below 500 or a warning at
500 and above. Checks with `.errif` or `.warnif` run after layout, so
`.errif end-start > 16` can check the size of a block declared later.
An unresolved check produces a warning. See also
[`.print` and shell pipelines](usage.md#shell-pipelines).

Use `.end` to stop processing the current input, including any macro or
include that contains the directive. A subsequent top-level file can
continue the assembly. The `.abort` directive stops the whole assembly
with an error.

[`.base64`](https://sourceware.org/binutils/docs/as/Base64.html) decodes
one or more comma-separated, double-quoted strings into the current
section. For example, `.base64 "Zg==", "b28="` emits `foo` with no
terminating zero. Each string must contain complete groups of four
Base64 characters. Use `=` or `==` for final padding and omit whitespace,
line breaks and escapes inside the quotes.

A `.set` assignment preserves earlier uses of the symbol. Reassigning a
name cannot replace a label or a protected `.equiv` or `.eqv` definition.
GNU [`.eqv`](https://sourceware.org/binutils/docs/as/Eqv.html) evaluates
the expression at each use. For example, `.eqv size, .-start` and
`size == .-start` both give the number of bytes since `start` at the
point where `size` appears in a data directive.
A later `.comm` declaration with a conflicting size keeps the established
nonzero size. An unresolved `.size` expression is an error.

Double quotes protect punctuation in GNU symbol names, for example
`.globl "foo.arch_core-avx2.0"`. Keep the quotes on the definition and
on references. A quoted string in `.ascii` or `.asciz` remains data.
An x86 symbol can also start with a dollar sign. In AT&T syntax
`mov $$foo,%eax` loads the address of `$foo` as an immediate.
Use `($foo)(%rip)` for a RIP-relative memory reference.

Numbered [subsections](https://sourceware.org/binutils/docs/as/Sub_002dSections.html)
collect noncontiguous code or data in one output section. For example,
`.text 1` selects subsection 1 of `.text` and `.text` returns to 0.
Use `.subsection n` to switch within the current section. Numbers range
from 0 through 8192. The assembler concatenates the streams in numeric
order before resolving branches and alignment. ARM and AArch64 keep a
separate literal pool in each stream.

`.previous` switches back to the preceding section and subsection.
On ELF, `.pushsection .data,2,"aw"` saves the current and previous
positions and opens subsection 2. Use `.popsection` to restore both.

[`.struct`](https://sourceware.org/binutils/docs/as/Struct.html) and
[`.offset`](https://sourceware.org/binutils/docs/as/Offset.html) switch
to the absolute section. Their argument sets `.` to an absolute value
and defaults to zero. Labels there are numbers. Reservations, zero
integer fields and alignment advance the counter without allocating
storage in the output file.

```asm
.struct 0
tag:    .byte 0
        .balign 4
length: .long 0
size = .
.previous
.byte tag, length, size
```

This emits `00 04 08` in the preceding subsection. A nonzero integer
field, string or float in the absolute section is an error. On x86,
fixed-size instructions also advance the counter, which lets a macro
measure an instruction. On V850 and RH850 use `.struct` for absolute
offsets because `.offset` acts as `.org`.

GAS [ignores `.extern`](https://sourceware.org/binutils/docs/as/Extern.html).
Undefined references are already external. A declaration alone creates
no symbol, and a later definition stays local unless exported.

`.ascii` and `.asciz` concatenate adjacent quoted strings. A comma starts
a new string, so `.asciz "a" "b","c"` emits `ab\0c\0`. The `.string8`,
`.string16`, `.string32` and `.string64` directives widen each input byte
and the terminating zero to the requested width in target byte order.
Use `.incbin "file",skip,count` for arbitrary binary data. Both numbers
are optional. The assembler skips that many bytes and reads at most
`count` bytes without adding alignment.

In an expression, `"a name"` denotes a symbol, so `.byte "abc"` normally
requests a one-byte reference to `abc`. Labels and expressions can join
adjacent quoted strings into a name, as in `"file" "-local"`.
GNU PowerPC treats a leading quoted `.byte` operand as a single raw
string. It copies backslashes literally and reads `""` inside the string as
one quote. Use `.ascii` for portable string data.

Integer data directives such as `.byte`, `.short`, `.word` and `.long`
accept a signed or unsigned value that fits the field. For `.byte` the
range is −128 through 255. With `--warn-truncate`, an out-of-range
constant produces a warning and emits its low bits in target byte order.
Standalone literals can have up to 128 bits. Expressions retain their
usual 64-bit precision and must fold to constants as the assembler reads
the directive. Instruction operands, relocation modifiers and values
that require later fixups keep their normal checks. The option applies
only to GNU syntax. See [warning options](usage.md#using-rsasm-with-gcc-on-x86-64-linux).

Write decimal floating-point constants with `.float` (also `.single` or
`.dc.s`), `.double` (also `.dc.d`), `.hfloat` or `.bfloat16`. On x86,
`.tfloat` and `.dc.x` emit ten bytes in x87 extended precision. Values
round directly to the destination precision with ties to even.
`.octa` takes signed or unsigned 128-bit integer literals in target byte
order. Use `.dc.a` for the GNU address width of the selected target.
It follows the ABI on x86, the banked address width on 68HC12 and the
selected core on [AVR](avr.md).

[`.dc`](https://sourceware.org/binutils/docs/as/Dc.html) writes a list of
values. [`.dcb`](https://sourceware.org/binutils/docs/as/Dcb.html) and
[`.ds`](https://sourceware.org/binutils/docs/as/Ds.html) take a count and
an optional fill, which defaults to zero. The suffixes `.b`, `.w` and `.l`
select one, two and four bytes. Omitting the suffix means `.w` except
for Z80 `.ds`, which counts bytes.

Use `.dcb.s 2,1.5` for two single-precision values or `.dcb.d` for doubles.
`.ds.s`, `.ds.d`, `.ds.x` and `.ds.p` take integer fills. For example,
`.ds.s 2,1` writes two 32-bit integers. Extended literals in `.dc.x` and
`.dcb.x` occupy ten bytes on x86 and twelve on M68K, where a zero word
separates the exponent from the significand.

`.nop` emits a NOP instruction and consumes a pending `.loc`.
`.nop size` repeats whole instructions to cover at least that many bytes.
The size must be known at assembly time. On x86, use `.nops size[,control]`
for an exact number of bytes of padding without a debug line entry.

`.balignw` and `.p2alignw` repeat a two-byte fill value. The corresponding
`l` forms use four bytes. Choose a padding length divisible by the fill
width for portable results. GNU as leaves partial fill units undefined.

`.zero count,fill` accepts an optional byte value. Symbolic `.space`
fills require a byte relocation for each copy. In a relocatable object
the count must be absolute. GAS `.fill` takes up to four bytes of the
value and zero-extends the rest of a larger unit.

Each item of a `.uleb128` or `.sleb128` list gets its own location counter.
Both directives accept standalone integer literals up to 128 bits.
`.sleb128 0xffffffffffffffff` writes a positive number in ten bytes,
while `.sleb128 -1` writes `7f`. An omitted operand warns and defaults
to zero. A zero operand reserves one byte in `.bss` or `.struct`.

## Motorola

```console
$ cat intena.s
        move.w  #$7fff,$DFF096          ; disable all Amiga interrupts
$ rsasm -a m68k -f bin --hex intena.s
33 fc 7f ff 00 df f0 96
```

Motorola covers vasm, Devpac and ASM-One source and was checked against both
vasm and GNU as `--mri`. Four rules in it catch people out:

- **A word in the first column is a label**, with or without a colon, so
  instructions have to be indented. `rts` written in column 0 assembles to no
  code at all — in both reference assemblers, not just here — and so does a
  dotted directive: `.section` in column 0 is a label, and the word after it
  is what the line is read as.
- **`.section` is GNU as's directive, `section` the Motorola one.** Neither
  reference reads a dotted directive at all, so the dot can only be GNU as's
  spelling: `section name[,type]` names a code, data or bss section, and
  `.section .tbss,"awT",@nobits` takes GNU as's flag string and type. A `#`
  where a line begins is a comment, as `*` is, which is what GNU as `--mri`
  reads; vasm calls it an error.
- **Word and long data, and instructions, are aligned to an even address.**
  vasm on its own defaults leaves a `dc.w` after a `dc.b` at an odd address;
  Devpac, GNU as and vasm's `-devpac` mode align it, and a 68000 faults on the
  alternative. GNU as's own m68k syntax aligns nothing, so this is a property of
  the dialect.
- **Instructions are assembled as written.** vasm's default optimizer turns
  `move.l #1,d0` into `moveq #1,d0`; rsasm, like GNU as, only chooses the
  shortest encoding of the instruction you wrote.

## The 8-bit dialect

For the 6502 family, `.setcpu "65C02"` changes the instruction set from
that point in the file. The short forms `.p02`, `.psc02`, `.pc02`, `.p4510` and
`.p816` select 6502, 65SC02, 65C02, 4510 and 65816 respectively.
Switching resets direct-page and
immediate-width declarations. Use `.arch` for changes between families.
See [6502 and Z80 variants](retro-variants.md), [Motorola processors](motorola.md)
and [SPC700 and SWEET16](classic.md) for target-specific rules.

`8bit` reads the source people have for the 6502, the Z80, the 8080 and the
8051: ca65's for the 6502, Zilog's as GNU as and vasm read it, and Intel's as
AS reads it. Their spellings are one language — `$12`, `12H`, `%1010` and
`0x12` numbers, `$` and `*` for the location counter, `<`, `>` and `^` for
the bytes of an address, `DB`/`DEFB`/`.byte`, `DW`/`DEFW`/`.word`,
`DS`/`DEFS`/`.res`, `EQU`, `=`, `DEFL`/`SET`, `IF`/`ENDIF`, `MACRO`/`ENDM` or
`.macro`/`.endmacro`, ca65's `.segment` — and where the references disagree,
rsasm picks one and says so:

```console
$ cat hello.asm
bdos    equ 5
        org 100h                ; a CP/M program
start:  ld de,msg
        ld c,9
        call bdos
        ret
msg     db 'Hello$'
$ rsasm -a z80 -f bin --hex hello.asm
11 09 01 0e 09 cd 05 00 c9 48 65 6c 6c 6f 24
```

- **A word in the first column is a label, unless it is an instruction or a
  directive.** vasm and AS take any first-column word as a label; ca65 and
  GNU as want a colon and assemble `rts` written there. Both kinds of source
  work, except a colonless label spelled like a mnemonic, or a macro called
  from the first column.
- **`ORG` says where code is loaded.** The first `ORG` in a section is its
  address in the image, not padding: `ORG 100H` does not put 256 zeros in
  front of a CP/M program. A later `ORG` pads up to its address, as vasm and
  AS do; ca65 does not pad.
- **Zero page is chosen as ca65 chooses it:** for a constant or `ORG`-placed
  label known before its use, and for `<addr`; a forward reference is
  absolute, and `z:`/`a:` override either way. vasm, a multi-pass assembler,
  picks zero page for forward references too.
- **The location counter in a data list is each item's address**: `.word
  *, *` is two different values, as in ca65, vasm and GNU as. AS keeps the
  statement's address.
- Punctuation comparisons such as `=` give 1 when true, as in ca65 and AS.
  These operators have C's precedence, where ca65 binds `&` as tightly as `*`.
- [8080 and 8085 source](retro-variants.md#z80-family) also accepts Intel's
  word operators. For example, `MVI A,HIGH target` loads the high byte of
  an address and `IF size GT 255` tests an unsigned 16-bit value.

### Intel 8051 and 8052

Use `-a 8051` for the original MCS-51 or `-a 8052` for the same 255 opcodes
and the additional Timer 2 names. The aliases are `i8051`, `mcs51`, `mcs-51`
and `i8052`, `mcs52`, `mcs-52`. Both targets use Intel mnemonics.

```console
$ cat blink.asm
LED     BIT     P1.0
        ORG     30H
MAIN:   MOV     TMOD,#01H
LOOP:   CPL     LED
        ACALL   DELAY
        SJMP    LOOP
DELAY:  DJNZ    R7,DELAY
        RET
$ rsasm -a 8051 -f ihex --hex blink.asm
:0C003000758901B290113980FADFFE22C0
:00000001FF
```

- **A bit is written `byte.bit`,** `P1.3` or `20H.5`, and the `.` splits the
  whole operand as AS splits it, so `20H+1.3` is bit 3 of 21H. Only 20H to
  2FH and the registers at a multiple of 8 have bits; AS warns about other
  bytes, or for 30H to 3FH says nothing, and assembles a bit of some other
  byte, where rsasm refuses them.
- **Device names.** The 8-bit dialect defaults to `$MOD51`. It predefines
  the selected processor’s register and bit names in upper and lower case,
  as in AS’s `stddef51.inc`. A label or `EQU` can replace one. To supply
  your own definitions, put `$NOMOD51` at the start of the source. Choose
  at most one module control before any program statements. `$NOMOD51`
  also disables the special spelling `CY`. Use `C` for the carry.
- **Register banks.** `USING n` selects bank 0 through 3. It defines
  `AR0`–`AR7` as direct addresses from `n * 8` through `n * 8 + 7`.
  Under `$MOD51` you can also write `USING Bank2`. The directive emits
  no instructions. Set the PSW bank bits separately at run time.
- The 8052 adds `T2CON`, `RCAP2L`, `RCAP2H`, `TL2` and `TH2`. Timer 2
  exposes pins `T2` and `T2EX`, interrupt bits `ET2` and `PT2`, and control
  bits `CPRL2`, `CT2`, `TR2`, `EXEN2`, `TCLK`, `RCLK`, `EXF2` and `TF2`.
  SDCC spellings `CP_RL2`, `C_T2` and `T2CON_0` through `T2CON_7` work too.
  For example, `SETB TR2`, `SETB T2CON.2` and `SETB T2CON_2` all start the
  timer and assemble to `d2 ca`.
- **`CY` is the carry flag wherever `C` could stand,** as in AS: `CPL CY` is
  the one-byte `CPL C`, and `JB CY,$` tests bit D7H.
- **`JMP` and `CALL` become the shortest jump that reaches,** `SJMP`, then
  `AJMP` or `ACALL`, then `LJMP` or `LCALL`, with every size picked again on
  each pass, as AS picks them.
- **`AJMP` and `ACALL` reach the 2 KiB block of the address after them,**
  which is where the CPU takes the block from. AS and sdas8051 test the
  instruction's own address, and differ from rsasm, and the CPU, only for
  one in the last two bytes of a block.
- **`DW` is low byte first,** as in AS; sdas8051's `.dw` is high byte first.
  A 16-bit instruction operand, `LJMP 1234H` or `MOV DPTR,#1234H`, is high
  byte first in every assembler, as the CPU reads it.

#### ASM51 address declarations

| Declaration | Address range | Use |
|---|---|---|
| `count DATA 30H` | 00H–FFH | Direct byte, as in `INC count` |
| `stack IDATA 60H` | 00H–FFH | Internal RAM pointer, as in `MOV R0,#stack` |
| `buffer XDATA 8000H` | 0000H–FFFFH | External RAM pointer, as in `MOV DPTR,#buffer` |
| `entry CODE 0100H` | 0000H–FFFFH | Jump or call target |
| `led BIT P1.3` | 00H–FFH | Bit operand, as in `SETB led` |
| `port SFR 99H` | 00H–FFH | AS spelling for a directly addressed byte |
| `latch SFRB 90H` | 20H–2FH or an SFR at a multiple of eight | Direct byte with addressable bits |

rsasm checks the declaration range even for unused names. It checks
instruction operands after forward references resolve. `MOV A,led`
requires a byte, while `MOV C,led` reads the declared bit. An immediate
can load an address in any space if the value fits. An `EQU` alias or
an offset such as `buffer+3` keeps the address space. A difference within
one space is a number. Numeric literals remain valid in any space.
The byte in a `byte.bit` selector must be a direct address, even when
the result is used in an immediate or data list. The bit number can be
any absolute expression from 0 to 7. With `pin EQU 2`, `SETB P1.pin+1`
sets bit 3 of P1.

#### ASM51 absolute segments

Assembly begins in `CSEG`, the code segment. Use `DSEG`, `ISEG` and `XSEG`
for direct, indirect and external byte addresses. Use `BSEG` for bit
addresses. These segments each have their own counter starting at zero.
`AT` gives a starting address. Omitting `AT` resumes the selected segment.
`ORG` changes the current counter and `$` reads it. In code, `ORG $+5`
skips five bytes after the preceding instruction, even when its length
changes during layout. The code image must fit in 64 KiB.

```asm
        DSEG AT 30H
count:  DS 1
        XSEG AT 8000H
buffer: DS 256
        BSEG AT 3
ready:  DBIT 1
        CSEG AT 40H
        MOV count,#0
        MOV DPTR,#buffer
        SETB ready
```

In RAM segments, `DS` reserves bytes and `DBIT` reserves bits in `BSEG`.
Both require a known count. Labels take the active segment’s address
space. Only `CSEG` contributes bytes to a binary or Intel HEX image.
The example writes eight bytes at 40H. A device may implement less
memory than its address widths allow.

## Renesas CC-RL, CC-RH and CC-RX

`ccrl`, `ccrh` and `ccrx` read source written for the assemblers of Renesas's
RL78, RH850 and RX compiler packages. GNU as stays the default for those
targets, because
GNU-syntax source would not always be refused in the vendor dialects — it
would sometimes mean something else — so the dialect has to be asked for:

```console
$ cat start.asm
        .CSEG   TEXT
_start: MOVW    SP, #LOWW(0xFFE00)
        MOV     [HL], #0                ; CC-RL's shorthand for [HL+0]
        BR      !!_main
$ rsasm -a rl78 -d ccrl -o start.o start.asm
```

What is covered, from the *CC-RL Compiler User's Manual* (R20UT3123EJ0115)
and the *CC-RH Compiler User's Manual* (R20UT3516EJ0113):

- comments, both number notations (CC-RL), escapes in strings, `@` in symbols
- each assembler's own operator precedence, 32-bit `>>`, and the `HIGH`,
  `LOW`, `HIGHW`, `LOWW` and `HIGHW1` separators
- `.CSEG`/`.DSEG`/`.SECTION` with their relocation attributes, default names
  and alignments, `.ORG`, `.OFFSET`, `.ALIGN`, the `.DB` family, `.EQU` and a
  redefinable `.SET`, `.PUBLIC`/`.EXTERN`/`.WEAK`
- the `$IF`/`$IFDEF`/`$ELSEIFN` family, `$INCLUDE`, `$BINCLUDE`, and macros with
  named parameters, `.LOCAL`, `?`/`~` concatenation, `.REPT` and `.IRP`
- CC-RL's `[DE]`/`[HL]` zero-displacement shorthand and
  [bit sections and symbols](renesas-linking.md#cc-rl-bit-symbols) with
  `.BSEG`, `.DBIT`, `.EXTBIT`, `DATAPOS` and `BITPOS`
- CC-RH's instruction expansions — `mov 0x10, r10` is a `movea`, `add
  0x12345, r10` a load into `r1` — its `#label`/`!label` references, condition
  suffixes (`setfgt`, `cmovz`, `cmpfeq.s`), [GP and EP offsets](renesas-linking.md#cc-rh-relative-addressing), `jr22`/`ld23.w`-style width
  spellings, `push`/`pushm`, and byte-sized `prepare`/`dispose` frames

In CC-RL, `LOW`, `HIGH`, `LOWW` and `HIGHW` work on addresses supplied by
the linker as well as on constants. For a three-byte far pointer, write
`.DB2 LOWW(label)` followed by `.DB LOW(HIGHW(label))`. Place addends
inside the operator, as in `MOV A,#HIGH(label+1)`. RX and RL78 ELF also
support label differences across sections, including jump-table entries.

CC-RX has a directive set of its own, covered from the *CC-RX Compiler User's
Manual* (R20UT3248EJ0115): `B`/`O`/`H` number suffixes, names with `$` and
`.`, `$` as the location symbol, its operator precedence, `.SECTION` with
`CODE`/`ROMDATA`/`DATA` and `ALIGN=`, `.ORG` and `.OFFSET` with the NOP code
or `FILL` as padding, `.ALIGN`, `.BLKB` to `.BLKD`, `.BYTE`/`.WORD`/`.LWORD`,
`.EQU`, `.GLB`/`.WEAK`, `.INCLUDE`, `.END`, `.IF`/`.ELIF`, `.DEFINE`, `?:`
temporary labels, the `__PID_R0`-`__PID_R15` register names, and macros with
`..MACPARA`, `.MREPEAT`/`..MACREP`, `.LOCAL` and `@` concatenation.

```console
$ cat reset.src
        .SECTION P,CODE
        .GLB    _start
_start: MOV.L   #0FFH:8, R1
        ADD     400[R1], R2
        BRA     ?+
        NOP
?:      RTS
        .END
$ rsasm -a rx -d ccrx -o reset.o reset.src
```

[Linking Renesas assembly](renesas-linking.md) explains how to use
`STARTOF`, `TOPOF`, `SIZEOF` and the split interrupt vector sections
generated by `.VECTOR` and `.RVECTOR`. It includes an RL78 example
that links two object files with GNU ld.

### CC-RX register and data options

For position-independent data in CC-RX, `-pid` sets the RX ELF PID flag
and makes `__PID_REG` refer to R13. Each fast-interrupt register selected
with `-fint_register=0` through `-fint_register=4` moves the PID register
down one, ending at R9. The compiler chooses different access sequences
for `-pid=16` and `-pid=32`. Both assembler options preserve the sequence
written in the source, such as `MOV.L item-__PID_TOP:16[__PID_REG],R5`.
Use the same fast-interrupt count in every module. GNU ELF records only
the PID flag. To reserve the register without setting that flag, use
`-nouse_pid_register`. This rejects direct use of its name and allows the
substitute names.

CC-RH supports lists of floating-point literals and absolute integer
expressions with `.float` and `.double`. In CC-RX, use one decimal floating-point
literal per directive in a `ROMDATA` section. Set its byte order by placing
`.ENDIAN BIG` or `.ENDIAN LITTLE` immediately after `.SECTION` or `.ORG`.
The order applies to the whole section, even when reopened, including
`.WORD`, `.LWORD`, `.FLOAT`, `.DOUBLE` and symbol references. Instructions
and the RX ELF container remain little-endian.

```asm
        .SECTION C,ROMDATA
        .ENDIAN BIG
        .WORD   1234H
        .FLOAT  5E2
        .DOUBLE -.5E0
```

CC-RX string functions count characters starting at position 1.
`.LEN{"abc"}` gives 3, `.INSTR{"japanese","se",1}` gives 7 and
`.SUBSTR{"abcd",2,2}` yields `"bc"`. An unsuccessful search or a
substring extending beyond the end gives numeric zero. In a macro,
single quotes around a parameter name substitute its argument.
Double quotes preserve the name as literal text.

```asm
emit    .MACRO value
        .MREPEAT .LEN{'value'}
        .BYTE .SUBSTR{'value',..MACREP,1}
        .ENDR
        .ENDM
        emit ABCD
```

A CC-RX bit length specifier fixes the field width. For example,
`MOV.L #5:16,R1` uses two immediate bytes, and `MOV.L 4:8[R1],R2`
uses one displacement byte containing 1 because the load is in longwords.
`:5` displacements require a short `MOV` or `MOVU` and a known value.
For a symbol resolved at link time the linker checks the range. Make
sure the symbol is aligned to the operand size, as GNU ld can discard
low bits when scaling a word or longword displacement.

No Renesas assembler can be run here, so rsasm's reading of the manuals is
checked the only way it can be: each case in `tools/xas-diff/rl78-ccrl-pairs.txt`,
`rh850-ccrh-pairs.txt` and `rx-ccrx-pairs.txt` pairs vendor source with the
GNU-syntax program it means, and `tools/xas-diff/run.sh` requires rsasm's
bytes for the first to equal GNU as's for the second. Placement is the
linker's: an `AT` attribute or `.ORG` names the section (CC-RL, CC-RH) or pads
it (CC-RX) as the manual says, but the start address is not recorded.

## NASM

`-d nasm` reads NASM source, including [OMF segments, groups, selector
expressions and far calls](omf.md). It supports these features.

- a preprocessor run a line at a time as NASM's is — `%define`/`%xdefine`/
  `%assign`/`%undef`, `%macro` with parameter ranges, defaults, greedy `+`
  params, `%0`, `%rotate`, `%%` labels and `%00` label capture, `%rep`/
  `%exitrep`, the `%if`/`%elif`/`%else` family (`%ifdef`, `%ifmacro`, `%ifidn`,
  `%ifnum`, `%ifstr`, `%ifctx` …), `%include`, `%strlen`/`%substr`/`%defstr`,
  `%push`/`%pop` contexts with `%$` locals, and `%error`/`%warning`
- `db`/`dw`/`dd`/`dq`/`dt` with single-, double- and backquoted strings, the
  `resb` family, `times n <stmt>` (including `times 510-($-$$) db 0`), `incbin`,
  `equ`, `struc`/`endstruc`/`istruc`/`at`/`iend`, `align`/`alignb`, and
  `absolute`
- `section`/`segment` with attributes (`progbits`, `nobits`, `alloc`, `exec`,
  `write`, `align=`), `bits 16/32/64`, `org`, `global`/`extern`/`common`/
  `static` with `:function`/`:data` and sizes, `default rel`/`abs`, `$`/`$$`
  and `.local`/`..@` labels
- Immediate sizes can depend on forward constants and label differences.
  `mov rax,len` can use a 32-bit register write when `len` is a nonnegative
  32-bit constant. `mov rax,strict qword len` keeps the eight-byte immediate,
  while `mov rax,dword len` requests a sign-extended four-byte immediate.
  `strict` also disables shortening for `push`, `imul` and integer arithmetic.
- Direct far jumps and calls in 16- and 32-bit code take `segment:offset`.
  The optional `word` or `dword` specifies the offset width. For a far pointer
  in memory, use `far` explicitly, as in `jmp far [bx]` or `call far dword [eax]`.
  Long mode accepts indirect far pointers and defaults to a 64-bit offset.
- x87 register names `st0` through `st7`, implicit `st0` for comparisons and
  conditional moves, and the popping arithmetic shorthands. For example,
  `fsub` with no operands means `fsubp st1, st0`, while `fsub st1`
  subtracts from `st0` without popping.
- NASM's operand syntax: the `byte`/`word`/`dword`/`qword` size keywords with
  no `ptr`, `short` and `near` on a branch, `[rel x]` and `[abs x]`, segment
  overrides `[es:di]`, the moffs accumulator forms, and 8086 16-bit
  addressing
- For ELF position-independent code, `wrt` accepts `..plt`, `..got`, `..sym`,
  `..gotoff` and `..gotpc`. As described in the NASM manual's ELF PIC section,
  `dd _GLOBAL_OFFSET_TABLE_ wrt ..gotpc` measures from the start of the
  section. In a RIP-relative `lea`, `[rel _GLOBAL_OFFSET_TABLE_ wrt ..gotpc]`
  addresses the GOT base directly (AMD64 psABI `R_X86_64_GOTPC32`).
  For initial-exec TLS use `mov eax,[tid wrt ..tlsie]` in ELF32 or
  `mov rax,[rel tid wrt ..gottpoff]` in ELF64. Declare `tid` as external or
  define it in a TLS section such as `.tdata` or `.tbss`.

Much of what looks like NASM directive syntax — `section`, `global`, `struc`,
`align` — is macros in NASM's standard macro set wrapping a bracketed
primitive, `[section .data]`; rsasm defines the same macros, so `__SECT__` and
the rest behave as they do there.

```console
$ cat boot.asm
        org     0x7c00
        bits    16
start:  mov     ax, 0x1234
        jmp     start
        times   510-($-$$) db 0
        dw      0xaa55
$ rsasm -d nasm -f bin -o boot.bin boot.asm   # a 512-byte boot sector
```

### Addressing in 64-bit mode

Under `default rel`, ordinary symbol references are RIP-relative. FS and
GS keep absolute addressing unless the source explicitly requests `rel`.
For a 64-bit absolute address, `mov rax,[qword 0x100000000]` uses the
accumulator's full-width address field. An unqualified address outside
the signed 32-bit range also uses this field where available. The usual
64-bit addressing mode with a base register sign-extends its displacement.
An out-of-range displacement is an error.

### Repeating data

`times 8-($-$$) db 1,2` evaluates the count after layout. At offset
three this emits five complete copies of the pair. Instructions, symbolic
fields, `incbin` and reservations can also repeat with a count that depends
on preceding branches. Each branch uses its own address when choosing
a short or near encoding. For example, `times 66 jmp $` in 32-bit mode
produces 64 short jumps back to the start of the statement and two near
jumps. Forward constants can still select shorter immediates. An address
that needs a relocation keeps a field wide enough for the linker.

In `times n resw m`, both counts must be nonnegative and the reservation
occupies `2 * m * n` bytes. The `times` count is limited to 268,435,456.
The size of a reservation must fit in a signed 64-bit integer. A sparse
[OMF segment](omf.md) can reserve up to 4 GiB with `use32`.

A decimal point distinguishes a floating-point constant from an integer.
For example, `dw 1.0` stores the half-precision value `00 3c`.
`db`, `dw`, `dd`, `dq`, `dt` and `do` store floating-point values in
8, 16, 32, 64, 80 and 128 bits respectively.

`db 3 dup(0)` emits three zero bytes. The [NASM data declaration
grammar](https://www.nasm.us/doc/nasm03.html) permits nested and typed
lists. For example, `db 2 dup(1, 2 dup(3))` emits `01 03 03 01 03 03`.
The count must be known when parsed and the list must be nonempty.
Use `?` for uninitialized storage.

### Comparison tests

`tools/nasm-diff/run.sh` assembles a corpus of whole programs with rsasm
`-d nasm` and with NASM 2.16.03 (built by `tools/oracles/build.sh`), and
compares the flat binaries byte for byte and the ELF objects section by
section, relocations and global symbols included. Local symbols are not
compared in ELF objects: NASM writes every label into the symbol table, where
rsasm, like GNU as, keeps them to itself, and a linker never sees the
difference. `-f win64` and `-f win32` objects are compared whole, as
`tools/coff-diff/canon.sh` prints them; see [PE/COFF](coff.md).
