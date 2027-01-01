# Motorola 6800, 6809, 68HC11, 68HC12 and related processors

Build with the default features or `--no-default-features --features retro`.
Select the processor with `-a` and use `-f bin` or `-f ihex` for big-endian
flat images, or [VOBJ](vobj.md) for relocatable objects.
`68hc11` and `68hc12` also support [ELF32](elf.md#elf32-for-16-bit-code).

| Target | Also accepts | Instruction set |
|---|---|---|
| `6800` | `m6800`, `mc6800`, `6802`, `6808` | Original MC6800 |
| `6801` | `m6801`, `mc6801` | Adds D arithmetic, multiply, X stack operations and direct JSR |
| `6803` | `m6803`, `mc6803` | Same instructions as the 6801 |
| `68hc11` | `hc11`, `m68hc11`, `mc68hc11` | Adds Y, divide, bit masks and bit branches |
| `68hc12` | `hc12`, `m68hc12`, `mc68hc12`, `cpu12` | Original M68HC12 instruction set and PC-relative move behavior |
| `6809` | `m6809`, `mc6809`, `6809e` | MC6809 direct page, indexed modes and S/U stacks |
| `6309` | `hd6309`, `h6309`, `6309e` | Hitachi HD6309 extensions |
| `turbo9` | `turbo-9` | MC6809 instructions and Turbo9 multiply/divide extensions |
| `konami2` | `konami-2`, `052001` | Original Konami-2 arcade processor |
| `konami2ext` | `konami-2ext`, `052526`, `053248` | Later revisions with extra word and block operations |

## Source conventions

The CLI defaults to the 8-bit dialect. Mnemonics and register names are
case-insensitive. Symbols are case-sensitive. A first-column word can
introduce a label without a colon. Use a colon for a label that is also
an instruction or directive. A semicolon begins a comment.

```asm
        org  $8000
start:  ldx  #message
loop:   ldaa ,x
        beq  done
        staa $1000
        inx
        bra  loop
done:   rts
message fcc  "Hi"
        fcb  0
        fdb  start
```

Save this as `example.s` and run
`rsasm -a 6800 -f bin -o example.bin example.s`. The first byte is
at address `$8000`. The final word contains `80 00`.

- `#` selects an immediate, `$` hexadecimal, `%` binary and `*` the current
  instruction address. `#<label` and `#>label` select its low and high byte.
- `FCB` and `FCC` emit bytes or strings. `FDB` emits 16-bit words.
  `RMB` reserves bytes. `DC.B`, `DC.W`, `DC.L` and `DS.B` also work.
- Direct addressing is selected for addresses in the direct page if
  the instruction supports it. `<` forces direct and `>` forces extended.
  Forward references participate in layout. Branch operands are targets,
  and out-of-range displacements are errors. For local targets the PC
  wraps at 64 KiB. For example, `BRA $0001` placed at `$FFFC` encodes
  an offset of +3. PC-relative indexed addressing uses the same rule.
  For relocations to external targets the linker checks the distance.
- GNU `.dc.a` writes two bytes on the 68HC11 and four on the 68HC12
  to accommodate banked addresses. Use `.dc.w` for a 16-bit value on either.
- With `-d gas`, use dotted GAS directives. With `-d mot`, indent instructions
  and directives so they are not read as labels.

## 6800, 6801, 6803 and 68HC11

The X index takes an unsigned offset from 0 through 255, with `,X` meaning
zero. The HC11 also accepts `,Y`. For example, `LDY 4,X` loads Y through
an X-relative address. On the HC11, `BSET $12,#$80` sets a direct bit mask
and `BRCLR 3,Y,#1,loop` branches if the selected bit is clear. Motorola's
space-separated mask and target notation is also accepted.

The original 6800 encodes `JSR $12` in extended mode. Direct JSR and ASLD
require a 6801 or later core.

References include Motorola's *M6800 Programming Reference Manual*,
*M6801 Reference Manual* and the [M68HC11 reference manual](https://www.nxp.com/docs/en/reference-manual/M68HC11RM.pdf).

## 6809, HD6309 and Turbo9

`SETDP $12` and `SETDP $1200` tell the assembler that addresses from
`$1200` through `$12FF` are direct. This directive emits no code. Your
program must also load DP. Use `<label` to require a direct reference and
`>label` for extended mode. A one-byte literal with `<` can specify the
offset within the page.

Use `DIRECT symbol` before referencing an imported symbol to request
a direct byte relocation in [VOBJ](vobj.md). For example, if `buffer`
links at `$1234`, this load reads from `$1235` through the offset `$35`.

```asm
        setdp  $12
        direct buffer
        lda    buffer+1
        ldx    >buffer
```

The byte relocation subtracts the page base from the symbol address.
`>buffer` still requests extended mode. For flat images rsasm already
chooses direct mode for all reachable addresses, including forward
references. A known off-page address uses extended mode unless explicitly
forced short. The fixed-page processors also accept `DIRECT` for imports
in page zero, including HC11 and HC12 ELF output.

```asm
        lda  #$12
        tfr  a,dp
        setdp $12
        ldb  $1234
        pshs d,x,y
        leax table,pcr
        lda  [b,x]
        puls d,x,y,pc
table:  fdb  $2000,$2100
```

- Indexed operands use X, Y, U or S. `,X` encodes the no-offset mode.
  `0,X` uses a five-bit displacement. Larger offsets expand to one or two
  extra bytes. Use `<1,X` or `>1,X` to force the extra byte or word.
- `A,X`, `B,Y` and `D,S` use accumulator offsets. `,X+`, `,Y++`, `,-U`
  and `,--S` update the index. Brackets select indirection, including
  `[$1234]` and `[,X++]`. Indirect updates must step by two.
- `label,PCR` and `label,PC` take the target address and compute a signed
  displacement from the instruction end. Use long branches such as
  `LBNE` when an 8-bit relative displacement would overflow. Word
  displacements reach any address within the 64 KiB address space.
- On the HD6309, use E, F or W as offsets. W as a base accepts `,W`,
  `offset,W` (16-bit), `,W++` and `,--W`, including their indirect modes.
  Examples of other extensions are `LDQ #$12345678`, `ADDR X,D`,
  `TFM X+,Y+`, `AIM #$FE,1,X` and `BAND A,1,2,$12`. Bit transfers
  accept either a byte offset within the direct page or a full address
  on that page.
- Turbo9 adds EMUL, EMULS, EDIV, EDIVS, IDIV, IDIVS and FDIV. FDIV
  uses the page-two opcode `$1019` from the Turbo9 RTL.

References include the [6809 and 6309 Programmer's Reference](https://www.manualslib.com/manual/4689651/Motorola-6809.html)
and [Turbo9 microcode](https://github.com/turbo9team/turbo9/blob/main/rtl/urtl/turbo9_urtl.asm).

## Konami-2

This processor has its own opcode map. `SETDP`, the S and U stack lists
and most 6809 operand spellings still apply. The direct and extended forms
both require postbytes. Use `[<address]` for indirect direct-page access
and `[address]` for indirect extended access. Constant index offsets take
one or two bytes. The processor samples PC before reading those bytes,
so a `label,PCR` offset is relative to the byte after the postbyte.

The transfer register field for D reads the whole accumulator and writes
only B. Use `TFR D,X` and `TFR X,B`. Examples of chip-specific mnemonics
are `SETLN #3`, `MULXY`, `DIVXB`, `BMOVE`, `MOVE` and `DBJNZ loop`.
Later revisions also accept `LSRDI #4`, `ASLWA 1,Y`, `INCW [D,U]`,
`BSET` and `BSETW`. For instructions with fixed registers, either omit
them or spell them out, for example `BMOVE Y,X,U` and `BSETW D,X,U`.

The opcode and addressing reference for this target is the
[Konami CPU model in MAME](https://github.com/mamedev/mame/tree/master/src/devices/cpu/m6809).
The two revision selectors follow the [vasm 6809 documentation](https://sun.hasenbraten.de/vasm/release/vasm.pdf).

## 68HC12

This target implements the original Motorola CPU12. The direct page is
fixed at zero. For example, `STAA $10` is direct and `STAA $1000` is
extended. `JSR` accepts both forms, while `JMP` uses extended or indexed.

```asm
        org  $4000
        ldx  #$1000
        ldy  #$2000
        ldd  #16
copy:   movb 1,x+,1,y+
        dbne d,copy
        call $5000,$10
        rts
```

- X, Y, SP and PC accept 5-, 9- and 16-bit displacements. `<1,X` and
  `>1,X` force 9 and 16 bits. `,X` means zero. Indexing also accepts
  A, B and D. Indirection requires `[D,X]` or a word offset like `[4,Y]`.
- Auto-update uses a constant step from 1 through 8 and X, Y or SP.
  Write `2,-SP` for predecrement or `2,SP+` for postincrement.
- With PC as the base, a displacement expression specifies a target
  address. The assembler accounts for mask, branch and page bytes at
  the end of an instruction. For `MOVB` and `MOVW` it applies the original
  M68HC12 instruction queue adjustments from the CPU12 manual, table 3-3.
  Later HCS12 processors have different behavior for these moves.
- `MOVB`, `MOVW`, `TBL` and `ETBL` accept only indexed modes that fit
  in one postbyte without indirection. Moves can also use extended
  addresses or an immediate source. Separate operands with commas.
- `CALL $5000,$10` and `CALL 2,X,$10` supply the page explicitly.
  `CALL [D,X]` and `CALL [2,Y]` read it from memory. `RTC` returns.
- The six loop branches take a counter register and a label within
  −256 to +255 bytes of the following instruction. Use `BRSET 1,X,#2,loop`
  for an eight-bit relative bit branch. `TRAP` requires a number in
  `$30..$39` or `$40..$FF`.

The [CPU12 Reference Guide](https://courses.washington.edu/mengr477/resources/CPU12RG.pdf)
and [CPU12 Reference Manual](https://www.secs.oakland.edu/~ganesan/old/courses/HC12%20Manual%20.pdf)
define the encodings used here. In particular, `ABA` is `18 06`, `EMACS`
starts with `18 12`, `ETBL` starts with `18 3F`, and `EXG D,X` is `B7 C5`.
These cases have separate tests because vasm 2.0f produces different bytes.
