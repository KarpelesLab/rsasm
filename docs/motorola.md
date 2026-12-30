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
