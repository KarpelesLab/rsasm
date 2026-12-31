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

Objects are ready for linker relaxation. Even a branch to a local label
carries a relocation. Code alignment and origin changes go in `.avr.prop`.
On a flat image, linker-only operations such as generating stubs are
unavailable.

## GNU AVR options

| Option | Effect |
| --- | --- |
| `-mrmw` | Enable `xch`, `lac`, `las` and `lat` on cores with these extensions. |
| `-mall-opcodes` | Allow all instructions and addressing modes. Like GNU as this picks the first matching opcode form, including the reduced-core form of `lds` and `sts`. |
| `-mno-wrap` | Reject out-of-range `rjmp` and `rcall` displacements on small devices. A relocated branch is still checked by the linker. |
| `-mno-skip-bug` | Suppress the warning for skipping a two-word instruction on affected cores. |
| `-mno-dollar-line-separator` | Allow `$` in symbol names, including the first character. |
| `-mno-link-relax` | Clear the ELF relaxation flag, omit `.avr.prop` and use section-relative relocations for local labels. |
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
