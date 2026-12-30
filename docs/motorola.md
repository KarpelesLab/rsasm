# Motorola 8-bit processors

Build with the default features or `--no-default-features --features retro`.
These targets produce big-endian flat images. Pass `-f bin` or `-f ihex`
and select the processor with `-a`.

| Target | Also accepts | Instruction set |
|---|---|---|
| `6800` | `m6800`, `mc6800`, `6802`, `6808` | Original MC6800 |
| `6801` | `m6801`, `mc6801` | Adds D arithmetic, multiply, X stack operations and direct JSR |
| `6803` | `m6803`, `mc6803` | Same instructions as the 6801 |
| `68hc11` | `hc11`, `m68hc11`, `mc68hc11` | Adds Y, divide, bit masks and bit branches |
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
  and out-of-range displacements are errors.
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
offset within the page. There is no separate `DIRECT symbol` declaration.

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
  `LBNE` when an 8-bit relative displacement would overflow.
- On the HD6309, use E, F or W as offsets. W as a base accepts `,W`,
  `offset,W` (16-bit), `,W++` and `,--W`, including their indirect modes.
  Examples of other extensions are `LDQ #$12345678`, `ADDR X,D`,
  `TFM X+,Y+`, `AIM #$FE,1,X` and `BAND A,1,2,$12`.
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
