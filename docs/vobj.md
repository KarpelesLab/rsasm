# Relocatable objects for retro processors

Use `-f vobj` to assemble a module before you know its load address. A
[VOBJ](https://sun.hasenbraten.de/vasm/) linker such as vlink assigns
addresses to the sections, resolves references and writes the image.
The built-in `--link` option does not read VOBJ.

The writer supports every target in the `retro` Cargo feature, plus
`78k0`. This includes the 6502, Z80, 8080, 8051 and Motorola families,
Jaguar GPU and DSP, PDP-11, SPC700, SWEET16, TR3200 and μnSP. Use the
same CPU and address width in the modules you link together. The
family name in the header cannot distinguish every instruction set.

## Link two 6502 modules

```sh
cat >main.s <<'ASM'
 .import draw
 .export start
start:
 lda #<draw
 ldx #>draw
 jsr draw
 rts
ASM
cat >draw.s <<'ASM'
 .export draw
draw:
 rts
ASM
rsasm -a 6502 -f vobj main.s -o main.o
rsasm -a 6502 -f vobj draw.s -o draw.o
vlink -brawbin1 -Ttext 0x8000 -o program.bin main.o draw.o
od -An -tx1 program.bin
# a9 08 a2 80 20 08 80 60 60
```

In the Rust API use `Options::new().with_format(Format::Vobj)`, set
the source dialect, assemble and check `finish()` before calling
`rsasm::output::vobj::build(&asm)`.

## What can be relocated

- Absolute addresses and PC-relative displacements in whole fields up to
  32 bits can refer to a symbol plus a constant. Prefer the long branch form
  for a target whose distance is unknown. The linker checks the final range.
- The 8-bit dialect supports low, high and bank byte selectors. Use
  `#>(table+1)` to add one before extracting the high byte.
- The writer splits Jaguar `MOVEI`, 8051 big-endian instruction addresses,
  WDC bank operands and μnSP `CALL` and `GOTO` into masked fields.
- μnSP uses 16-bit address units. A link address of `0x120000` corresponds
  to a flat image at byte address `--base 0x240000`. Keep labels, section
  sizes and fixups on whole words.
- The writer uses VOBJ version 1 for compatibility with vlink 0.17a.
  Fixed section addresses, ELF visibility, TLS, grouped or merged sections
  and relocations needing special encoding logic such as PDP-11 short
  branches are unsupported. Resolve those branches within a section.
  An ordinary forward `.org` within a section pads it to a relative offset.

The [link tests](../tools/vobj-check/run.sh) cover both byte orders,
word-addressed code, external calls, uninitialized storage and mixing
rsasm with a vasm object. To run them, build rsasm with all features and
run `tools/oracles/build.sh vlink vasm-6502` then `tools/vobj-check/run.sh`.
