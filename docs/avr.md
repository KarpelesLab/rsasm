# Microchip AVR

Select an instruction set by family or device. The default `avr` target
uses AVR2. Use `avr5` or `atmega328p` for the ATmega328P, for example.

```sh
rsasm -a atmega328p -o main.o main.s
rsasm -a avr5 -mgcc-isr -o handler.o handler.s
```

An explicit `-mmcu=atmega328p` or `.arch atmega328p` also selects the
device. Additional selections with the same ELF machine number combine
their instruction sets. Mixing incompatible cores is an error.

## GNU AVR syntax

Registers include `r0` through `r31` and `XL`, `XH`, `YL`, `YH`, `ZL`, `ZH`.
The reduced `avrtiny` core has only registers 16 through 31. Use `;` for
comments and `$` to separate instructions. The location counter in an
instruction operand points past that instruction, so `rjmp .` falls through.

Addresses are in bytes. Use `pm()` for a program word address, or `gs()`
where the linker may need to build a stub. Select individual bytes with
`lo8()`, `hi8()`, `hh8()` and `hhi8()`. For example, initialize a pointer
for an indirect jump with `ldi ZL, pm_lo8(target)` and
`ldi ZH, pm_hi8(target)`.

Two-word `lds` and `sts` accept 16-bit data addresses. In GNU syntax,
Clang can also spell an address from `0x8000` through `0xffff` as a
sign-extended 32-bit constant. For example, `lds r24,4294934528` encodes
the same address as `lds r24,0x8000`. The reduced-core forms on `avrtiny`
only accept addresses from `0x40` through `0xbf`.

GNU `.dc.a` and `.cfi_escape addr(...)` use two bytes for AVR1, AVR2,
AVR25, AVR35, AVR4 and AVR Tiny, including devices in those families.
The other AVR families use four bytes. Ordinary DWARF addresses always
occupy four bytes.

Objects are ready for linker relaxation. Even a branch to a local label
carries a relocation. Code alignment and origin changes go in `.avr.prop`.
When another section stores a distance between two code labels, the
assembler writes the byte count and an `R_AVR_DIFF8`, `R_AVR_DIFF16` or
`R_AVR_DIFF32` relocation. This lets the linker update the count as
instructions shrink. GNU ld reads the distance as signed. Use a field
wide enough for the original distance, for example `.word` for 200 bytes.

GNU ld 2.47 adjusts local symbols and relocation addends during relaxation.
To keep the distance correct across several shortened calls, rsasm
expresses the target relative to a local label at the earlier endpoint.
The field still contains the full distance before linking.

With `-mno-link-relax` or a flat image, the assembler writes the distance
alone. Flat images do not support linker-only operations such as generating
stubs.

## GNU AVR options

| Option | Effect |
| --- | --- |
| `-mrmw` | Enable `xch`, `lac`, `las` and `lat` on cores with these extensions. |
| `-mall-opcodes` | Allow all instructions and addressing modes. Like GNU as this picks the first matching opcode form, including the reduced-core form of `lds` and `sts`. |
| `-mno-wrap` | Reject out-of-range `rjmp` and `rcall` displacements on small devices. A relocated branch is still checked by the linker. |
| `-mno-skip-bug` | Suppress the warning for skipping a two-word instruction on affected cores. |
| `-mno-dollar-line-separator` | Allow `$` in symbol names, including the first character. |
| `-mno-link-relax` | Clear the ELF relaxation flag, omit `.avr.prop` and `R_AVR_DIFF*` and use section-relative relocations for local labels. |
| `-mlink-relax` | Restore the default relocation and alignment records. |
| `-mgcc-isr` | Enable GCC interrupt markers. |

An operand such as `ld r26, X+` updates the pointer and writes into the same
register. The result is undefined. The assembler warns on these combinations
unless `-mall-opcodes` is active.

## GCC interrupt handlers

Enable [GNU AVR interrupt markers](https://sourceware.org/binutils/docs/as/AVR-Pseudo-Instructions.html)
with `-mgcc-isr` when assembling AVR GCC output.

```asm
__vector_1:
    __gcc_isr 1
    saved = __gcc_isr.n_pushed
    lds r24, counter
    inc r24
    sts counter, r24
    __gcc_isr 2
    reti
    __gcc_isr 0, r24
```

The first marker saves the needed registers. Each `__gcc_isr 2` restores
them in reverse order. Write `reti` explicitly. There can be multiple exit
markers, or none. The final marker specifies an extra register to save and
ends the scan. In this example the generated entry saves r24 and SREG, so
`saved` is 2. Labels around the markers include the generated instructions
in their distances.

The scan follows GCC conventions for the temporary and zero registers,
r0 and r1 on standard cores and r16 and r17 on the reduced core. It also
accounts for implicit uses such as a multiply or a call. Other registers
must be preserved by the handler. An explicit write to SREG via `out` or a
store is indistinguishable from ordinary I/O during this scan. Save SREG
explicitly when writing a handler that relies on such operations.

## AVRASM2

Select Microchip's assembler syntax with `-d avrasm2` (alias `avrasm`).
The command line chooses `avr` when no target is given. A `.device` directive
or `-a` selects the chip. Use `-I` to add the directory containing your
device's definition file.

```sh
rsasm -d avrasm2 -I include -f ihex -o blink.hex blink.asm
```

```asm
.device ATmega328P
.def temp = r16
.equ count = 8

.dseg
buffer: .byte count

.cseg
.org 0
    rjmp reset
.org $10
reset:
    ldi temp, low(buffer)
    ldi r17, high(buffer)
    ldi ZL, low(2 * text)
    ldi ZH, high(2 * text)
    rjmp PC
text: .db "ready", 0
```

### Address units and files

| Segment | Address unit | Contents |
| --- | --- | --- |
| `.cseg` | 16-bit program words | Instructions and initialized data |
| `.dseg` | SRAM bytes | `.byte n` reservations |
| `.eseg` | EEPROM bytes | Initialized data and `.byte n` reservations |

Each segment has its own counter. `.org` sets that counter, and `PC` reads
it. Code and EEPROM start at zero. SRAM starts at the address in the
device's `SRAM_START` constant or the selected chip's memory map. Locations
in the code segment include both labels and branch destinations in words.
Use `2 * label` for a flash byte address such as an `lpm` pointer.
`rjmp PC` jumps to itself.

- `-f ihex` leaves gaps and reservations unprogrammed. A combined file places
  EEPROM at the AVR ELF toolchain's address `0x810000`, separate from flash.
  Check that your programmer accepts this convention.
- `-f bin` gives a contiguous flash image when flash and EEPROM are both
  present. Gaps between code ranges are zero-filled.
- ELF contains absolute assembler symbols. The code, SRAM and EEPROM
  sections are `.text`, `.bss` and `.eeprom`. All names must resolve during
  assembly. Linker relaxation is disabled to preserve absolute addresses.

### Source forms

- Names ignore ASCII case. Strings retain it. Use `;`, `//` or `/* ... */`
  for comments. Integer literals include `$2a`, `0x2a`, `0b101010` and `42`.
- `.equ name = value` defines a constant. `.set name = value` permits
  reassignment. `.def name = r16` defines a register alias and `.undef name`
  removes it.
- `.db`, `.dw`, `.dd` and `.dq` emit one, two, four and eight bytes per
  value, least significant byte first. `.db` accepts strings. In code, each
  odd-length `.db` ends with its own zero padding byte.
- Integer functions include `LOW`, `HIGH`, `BYTE2`, `BYTE3`, `BYTE4`, `LWRD`,
  `HWRD`, `PAGE`, `EXP2`, `LOG2`, `ABS`, `DEFINED` and `STRLEN`.
- `.macro name` through `.endmacro` or `.endm` defines a macro with
  `@0` through `@9` positional arguments. Conditions include `.if`, `.ifdef`,
  `.ifndef`, `.elif`, `.else` and `.endif`. Common header guards,
  `#include`, `#define`, `-D` and `#undef` work as well. The preprocessor
  supplies `__FILE__` and `__LINE__`. Undefined names in `#if` and `#elif`
  evaluate to zero.
- Use `.message`, `.warning` and `.error` with a quoted message.

### Preprocessor macros

The opening parenthesis in a function-like definition must immediately
follow the macro name. `EIGHT` below is an object-like constant. Each
function-like call must supply exactly the declared number of arguments.
Expansion preserves the grouping written in the definition.

```asm
#define EIGHT (1 << 3)
#define SQR(x) ((x)*(x))
#define LOAD(r,x) ldi r,x
LOAD(r16, SQR(EIGHT))
```

The instruction loads 64 into r16. Nested calls and definitions that
supply data directives are also supported. An omitted replacement is 1.

### Device headers

`#pragma AVRPART ADMIN PART_NAME ATtiny88` defines `__PART_NAME__` as the
string `ATtiny88` and sets `__ATtiny88__` to 1. Likewise, `#pragma AVRPART
CORE CORE_VERSION V2` sets `__CORE_VERSION__` and `__CORE_V2__`.

`#pragma AVRPART MEMORY` accepts `PROG_FLASH`, `EEPROM`, `INT_SRAM SIZE`
and `INT_SRAM START_ADDR`, each followed by an integer literal. These
values are in bytes. The declared SRAM start takes precedence over
`SRAM_START`. The assembler checks initialized values and reservations
against the declared memory ranges, including code padding.

The implementation follows chapters 3, 5, 6 and 7 of the
[Microchip AVR Assembler manual](https://onlinedocs.microchip.com/oxy/GUID-E06F3258-483F-4A7B-B1F8-69933E029363-en-US-2/GUID-07212E91-A6EC-488C-9580-F8ECB5B2D350.html).
The [AVRA assembler](https://github.com/Ro5bert/avra) provides an
independent check of common source forms. The assembler accepts the device
names known to GNU as 2.47 and an additional 146 from GCC 16.1. See
[device table generation](../tools/tables/README.md) for the source.

The dialect is a subset. Floating-point expressions, overlapping origin
ranges and the AT94K configurable memory partition are unsupported.
Listing directives and other pragmas, including part-specific instruction
lists, are accepted and ignored. Use `.device` to select the instruction set.
