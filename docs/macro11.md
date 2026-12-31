# PDP-11 MACRO-11 source

[Documentation](README.md) · [PDP-11 instructions](classic.md#dec-pdp-11)

Use `rsasm -d macro11 -f bin -o sum.bin sum.mac` to assemble DEC-style
source. The alias `-d macro-11` selects the same dialect. Both select
the PDP-11 backend automatically. With `-a pdp11` alone, rsasm reads
GAS source.

```asm
        .TITLE  SUM
        . = 1000
START:: MOV     #TABLE,R1
        MOV     #4,R0
        CLR     R2
10$:    ADD     (R1)+,R2
        SOB     R0,10$
        RTS     PC
TABLE:  .WORD   10,10.,^B1010,^X0A
        .END    START
```

The image starts at octal 1000. The first table entry is octal 10
(eight), and each of the other three entries is decimal ten. The loop
leaves 38 in R2. A leading absolute `. = address` selects the load address
in flat output. Later assignments can advance the location counter,
including `. = . + count` to leave space. `.END` stops assembly. Its
optional entry point has no representation in a raw binary.

## Expressions and symbols

- The initial radix is eight. `.RADIX 2`, `.RADIX 8`, `.RADIX 10` and
  `.RADIX 16` change it. A bare `.RADIX` restores octal. Prefix a term
  with `^B`, `^O`, `^D` or `^X` to override the radix. A hexadecimal value
  must start with a digit, as in `^X0FF`. A trailing period selects decimal.
- Binary `+`, `-`, `*`, `/`, `&` and `!` (inclusive OR) have equal precedence.
  Word arithmetic wraps at 16 bits. Division is signed. `^C` complements a
  term. Use angle brackets to group terms. `1+2*3` gives 9 and `1+<2*3>`
  gives 7.
- Symbols use letters, digits, periods and dollar signs. The first six
  characters are significant and case folds to uppercase. A semicolon
  starts a comment outside a literal. `NAME:` defines a label and
  `NAME::` exports it. Use `.GLOBL` or `.WEAK` for binding declarations.
- `N=4` assigns a value and `N==4` also exports it. `N=:4` and `N==:4`
  protect against reassignment. Global assignments require previously
  defined symbols. In relocatable output, `.DSABL GBL` requires undeclared
  references to have a definition or explicit global binding, until
  `.ENABL GBL`.
- `1$` to `65535$` are decimal local symbols. Each nonlocal label starts
  a fresh block. `.ENABL LSB` starts a block that spans nonlocal labels.
  `.DSABL LSB` restores normal block boundaries.
- Use `%0` to `%7` or the usual register names. `PTR=%1` defines a register
  alias usable in operands such as `(PTR)+`. `.ENABL AMA` changes ordinary
  PC-relative addressing to absolute addressing. `.DSABL AMA` restores
  PC-relative addressing. `.DSABL REG` suspends the default register names
  until `.ENABL REG`. Explicit `%n` register numbers remain available.

## Storage and source controls

| Form | Effect |
|---|---|
| `.BYTE 1,,3`, `.WORD 1,2` | Emit a list of bytes or little-endian words. Each empty entry gives zero. |
| `.BLKB n`, `.BLKW n` | Reserve bytes or words. The count must already be known and defaults to one. |
| `.EVEN`, `.ODD` | Add one zero byte if needed to reach the requested address parity. |
| `.WORD 'A,"AB` | Pack one or two characters, first character in the low byte. No closing quote is needed. |
| `.ASCII /Hello/<15><12>` | Emit a delimited string followed by carriage return and line feed. Strings and bracketed byte codes can alternate. |
| `.ASCIZ /A//B/` | Emit the entire string list followed by one zero byte. |
| `.RAD50 /ABC/`, `.WORD ^RABC` | Pack three characters into one word, octal 3223 here. Short groups are padded with spaces. |
| `.PACKED -1234,LEN` | Emit packed decimal digits with a final sign nibble and assign the optional symbol the digit count. Up to 31 digits are accepted. |
| `.INCLUDE "file.mac"` | Read a source file using the current dialect and radix. |

Use `.EVEN` after odd-length data before placing a word or instruction.
The assembler diagnoses odd word addresses and sections that exceed the
16-bit address space. `.REM &` opens a comment block that ends at the next
`&`. Another character can be used as the delimiter.

An include can nest five levels. Relative file names are searched beside
the current source, then in the `-I` directories and the working directory.
When the file has no extension, rsasm also tries `.MAC` and `.mac`.

`.DSABL LC` folds input to uppercase, including strings, until
`.ENABL LC`. `.ENABL CDR` ignores text after column 72 until `.DSABL CDR`.
Listing controls `.TITLE`, `.SBTTL`, `.IDENT`, `.LIST`, `.NLIST`, `.PAGE`
and the cross-reference controls `.CROSS`, `.NOCROSS` and `CRF` have no
effect on the emitted image.

## FP11 floating point

`.FLT2` and `.FLT4` take comma-separated decimal literals. Each value
starts with its high word, with the low byte first inside each word.
The conversion preserves all 56 significant bits of DEC D format.
`^F` encodes a one-word floating point term. Rounding uses the first
discarded bit. `.ENABL FPT` selects truncation and `.DSABL FPT` restores
rounding.

```asm
        LDF     #1.5,F0
        ADDF    #^O40200,F0
        MOV     #^F-1.0,R0
TABLE:  .FLT2   1.0,2.5E-1
        .FLT4   3.14159265358979323846
```

Numeric immediate sources for floating point operations use decimal
automatically. An explicit radix prefix instead supplies the raw word.
Both `F0` through `F5` and `AC0` through `AC5` name accumulators. See
[FP11 instructions](classic.md#fp11-floating-point) for operand modes.

## Program sections

`.PSECT` and `.CSECT` enter a named program section and resume its
previous location counter. With no name they reenter the initial
section. `.ASECT` selects the absolute section `.ABS.`. In flat output
an absolute section defaults to address zero. An initial assignment
such as `. = 1000` can choose its start. Avoid overlapping sections.

```asm
        .PSECT  CODE,I,RO
        MOV     #BUF,R1
        .SAVE
        .PSECT  STORE,D,RW
BUF:    .BLKB   80.
        .RESTORE
        RTS     PC
```

`I` and `D` select instructions or data. `RO` and `RW` set access,
and `ABS` and `REL` select absolute or relocatable placement. The DEC
linker options `GBL/LCL`, `OVR/CON` and `SAV/NOSAV` are checked across
declarations. rsasm emits one flat layout and has no overlay linker.

`.SAVE` and `.RESTORE` nest up to 16 levels. Use them as a pair when
temporarily switching to a different section. Writing into a saved
section before restoring it gives an error. A section directive or
`.RESTORE` starts a fresh local symbol block unless `LSB` is enabled.
For a flat image `.LIMIT` emits the lowest load address and the first
free address rounded up to a four-byte boundary.

## Macros and conditional assembly

Define macros with `.MACRO` and `.ENDM`. Parameter names in the body are
case-insensitive. A leading `?` requests a fresh local symbol when an
argument is missing. The following example branches around the addition
for a zero operand. Each call gets its own branch target.

```asm
        .MACRO  INCN REG,?DONE,STEP=1
        TST     REG
        BEQ     DONE
        ADD     #STEP,REG
DONE:
        .ENDM   INCN

        INCN    R0
        INCN    R1,STEP=4
```

- Supply arguments by position or by keyword. Protect spaces and commas
  with `<...>` or a delimited form such as `^/A,B/`. A backslash on a
  numeric argument passes its value in the current radix. An apostrophe
  beside a formal joins text during substitution.
- `.NARG` counts positional arguments, `.NCHR` measures text and `.NTYPE`
  reports the six-bit operand mode. `.MEXIT` leaves an expansion.
  `.MDELETE` removes a definition. `.MCALL` can check macros already in
  the source. `.ERROR` and `.PRINT` produce diagnostics.
- Use `.REPT n`, `.IRP item,<a,b,c>` or `.IRPC letter,<ABC>` through
  `.ENDR` to repeat a block.
- `.IF` through `.ENDC` selects a block. `.IFT`, `.IFF` and `.IFTF` select
  its true, false and unconditional parts. Use `.IIF NE,N,DEC R0` for a
  single statement. Tests include signed `EQ`, `NE`, `LT`, `LE`, `GT`, `GE`
  against zero, `DF` and `NDF` for defined symbols, `B` and `NB` for blank
  arguments, and `IDN` and `DIF` for text. `.ENABL LCM` makes text comparisons
  case-sensitive. rsasm reads each source once and selects `P2` for output.

## Scope and references

This is a source dialect for the [PDP-11 backend](classic.md#dec-pdp-11).
DEC object records, absolute-loader files, task building, macro libraries
and DEC listings are outside its scope. The DEC switches for absolute
loader output, automatic macro library searches and binary output
suppression (`ABS`, `MCL`, `PNC`) are unsupported. The final `.END` is
optional. The input is UTF-8. Use numeric
codes for bytes from the DEC Multinational Character Set.

The syntax follows the [PDP-11 MACRO-11 Language Reference Manual](https://bitsavers.trailing-edge.com/pdf/dec/pdp11/ias/v3.4/AA-KX10A-TC_PDP-11_MACRO-11_Language_Reference_Manual_198805.pdf),
DEC order AA-KX10A-TC, May 1988, chapters 2, 3, 6 and 7.
