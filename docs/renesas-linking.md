# Linking Renesas assembly

[Source dialects](dialects.md#renesas-cc-rl-cc-rh-and-cc-rx) · [ELF](elf.md)

## Section addresses and sizes

For an ELF object, the linker knows how sections from multiple modules
fit together. rsasm emits a reference to a symbol for each section
operator. Define the symbols you use in the linker script. Section
names keep their case, leading dots and any address suffix.

| CC-RL or CC-RH | CC-RX | Symbol | GNU ld definition |
|---|---|---|---|
| `STARTOF(TBL)` | `TOPOF TBL` | `__start_TBL` | `ADDR(TBL)` |
| `SIZEOF(TBL)` | `SIZEOF TBL` | `__size_TBL` | `SIZEOF(TBL)` |
| `STARTOF(TBL) + SIZEOF(TBL)` | `TOPOF TBL + SIZEOF TBL` | `__stop_TBL` | `ADDR(TBL) + SIZEOF(TBL)` |

The last row denotes the address immediately after the section.
For example, `STARTOF(.text)` needs `__start_.text = ADDR(.text);`.
CC-RH accepts these operators in `.dw`. CC-RL allows them inside
address selectors such as `LOWW(STARTOF(TBL))`. In both dialects,
the sum in the table is the permitted arithmetic combination.
CC-RX requires whitespace between the operator and the section name.

For flat images, rsasm computes the bounds directly from the final
layout, including section alignment, instruction relaxation and the
base address. Every referenced section must exist in the input.

## Example with two input files

[The first module](../examples/renesas/bounds.asm) stores the start,
size and end of `TBL`, then the low word of the end and the bank byte
of the start. It also contributes three bytes followed by an alignment
byte. [The second module](../examples/renesas/extra.asm) contributes
two bytes. [The linker script](../examples/renesas/bounds.ld) collects
both contributions at `0x12344` and defines all three symbols.

From the repository root, with GNU binutils for RL78 on your path, run

```sh
rsasm -a rl78 -d ccrl -o bounds.o examples/renesas/bounds.asm
rsasm -a rl78 -d ccrl -o extra.o examples/renesas/extra.asm
rl78-elf-ld -T examples/renesas/bounds.ld -o bounds.elf bounds.o extra.o
rl78-elf-objdump -s bounds.elf
```

The table occupies six bytes and ends at `0x1234A`. GNU binutils 2.47
shows the following contents.

```text
Contents of section .text:
 0100 44230100 06000000 4a230100 4a2301
Contents of section TBL:
 12344 01020300 0405
```

## Interrupt vectors

ELF uses Renesas's `-split_vect` convention. Each declared interrupt
vector gets a read-only section. A CC-RL `handler .VECTOR 0x14` creates
`.vect14` with a two-byte code address. The address must be even and
between 0 and 0x7E. A CC-RX `.RVECTOR 50,handler` creates `C$VECT50`
with a four-byte address. The number is 0 through 255 and the handler
must be defined in the same source module. Unused entries have no
section. Place the entries in a linker script and keep them when using
`--gc-sections`. For example, use the appropriate rule for your target
inside `SECTIONS`.

```ld
.vect14 0x14 : { KEEP(*(.vect14)) }
C$VECT50 (vector_base + 4 * 50) : { KEEP(*(C$VECT50)) }
```

For a flat binary, write the complete vector table at the desired
location with `.DB2` or `.LWORD`.
