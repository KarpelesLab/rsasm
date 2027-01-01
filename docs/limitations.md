# Limitations

[Documentation](README.md) · [Project overview](../README.md)

Coverage varies by architecture and dialect. Check the [target list](architectures.md)
and the relevant format guide before using compiler-generated input.

## Source and object formats

- The [OMF writer](omf.md) omits COMDAT selection
  and symbolic debug records beyond line numbers.
- [CC-RL bit symbols](renesas-linking.md#cc-rl-bit-symbols) shared across
  modules use a pair of ELF symbols. A Renesas object that encodes the
  position differently needs an explicit position symbol at link time.
- GNU ld 2.47 supports only a subset of the RH850 ABI's GP and EP relocations.
  See [CC-RH relative addressing](renesas-linking.md#cc-rh-relative-addressing).
- Renesas section operators in ELF require [linker script symbols](renesas-linking.md).

## ISA extensions and debugging

- In [ARMv8.1-M vector code](armv8-m.md#mve-vectors-and-predication),
  use `.i16` or `.i32` on `vshrnb` and `vshrnt`. On unsigned suffixes rsasm
  and LLVM encode a plain narrowing shift, while GNU as 2.47 can emit a
  rounding shift.

## RISC-V, TLS and MIPS

- [RISC-V ISA changes](riscv.md) must keep the target width. Custom
  vendor mnemonics are unsupported. Use [`.insn`](riscv.md#explicit-instruction-encodings)
  for a known encoding. Vector register groups depend on runtime SEW and
  LMUL. rsasm checks the constraints implied by the instruction itself.
- ELF thread-local relocation operators require ELF output.
  [Mach-O](macho.md) uses a descriptor for each thread-local variable.
  [PE/COFF](coff.md#windows-thread-local-storage) uses the image’s TLS index and section-relative offsets.
- [MIPS](mips.md) supports standard 32-bit instruction words. MIPS16 and
  microMIPS are unsupported. ISA selection covers the implemented
  instructions. Several extension declarations, including MSA and DSP,
  currently record the object's ABI requirements only.
  Five spellings GNU as takes are refused with
  the reason: `%neg` written as the outermost operator, which GNU as stops
  on with an internal error; a number under a composite operator, which it
  relocates against nothing; `%half` of a number, for which it writes the
  value in place of the instruction; `.gpdword` in an o32 object, where it
  writes two relocation entries for the one field and no linker reads them;
  and an addend wider than a signed 16-bit field on a `%got` of a local
  symbol, which GNU as puts in the field as a high half and refuses for a
  global symbol. For `.tpreldword`, LLD links the eight-byte thread-pointer
  offset on o32, n32 and n64. GNU ld 2.47 supports this relocation on n64
  and reports it as unsupported on both ELF32 ABIs.

## Arm architecture selection

- The `arm` and `thumb` targets use `neon-vfpv4` by default. An explicit
  `-mcpu=` or `-march=` and [M-profile directives](armv8-m.md) use the
  selected processor's floating-point features. Other `.cpu` and `.arch`
  directives preserve the default unit. Use `.fpu softvfp` to turn it off.
- ARM floating-point, SIMD, DSP and MVE attributes reflect the selected
  features. Other build attributes combine the effect of each extension
  separately. Some combinations, especially removing a previously added
  core extension, can differ from GNU as.
- With a D16 floating-point unit, rsasm rejects `d16` through `d31` even
  on transfers between D registers and core registers. GNU as 2.47
  accepts some of these transfers despite the missing registers.
- ARM requires an ARMv8 floating-point unit for the
  [ARMv8 conversion and rounding instructions](architectures.md#armv8-extensions).
  GNU as 2.47 accepts some scalar Thumb forms with an older unit. rsasm
  rejects `pc` in CRC32 instructions where GNU as issues a warning.
  The fractional width of a half-precision vector conversion is limited
  to 16 bits. GNU as 2.47 can accept larger widths and emit invalid words.
- [M-profile system registers](architectures.md#thumb-m-profile-registers)
  are checked against their architecture level. GNU as 2.47 accepts
  some later register selectors even on ARMv6-M.
- On [ARMv8-M Baseline](armv8-m.md#thumb-widths), conditional branches
  stay narrow even when their target is external. GNU as 2.47 can relax a
  conditional branch to a Thumb-2 instruction unavailable on this profile.
  It can also emit a wide register-to-register `mov`. rsasm restricts the
  wide form to `movw` immediates.
- AArch64 checks the shared requirements of a mnemonic for some
  handwritten encodings. Generated encodings and matrix instructions
  check the specific form. [System register names](architectures.md#aarch64-system-registers)
  check known extension and profile requirements. An architecture version
  alone cannot predict which optional system registers a chip implements.

## 8-bit targets, m68k and AVR

- For [classic processors](classic.md), external references require a
  [VOBJ relocation](vobj.md#what-can-be-relocated) for the operand.
  μnSP uses mnemonic syntax and covers ISA 1.0 and 1.1. PDP-11 defaults
  to GAS syntax. The optional [MACRO-11 dialect](macro11.md) omits DEC
  object records, listings and macro libraries.
- The [Motorola 8-bit targets](motorola.md) omit vasm's optional
  optimizer switches. HC12 uses the original CPU12 move rules.
- On [6502 variants](retro-variants.md#ca65-procedures-and-scopes), forward
  `.sizeof` references are an rsasm extension. Conditions, repeat counts
  and field declarations still require a known size when read.
- [8051 and 8052](dialects.md#intel-8051-and-8052) lack the extended
  80C320, 80C390 and 80251 instructions. The 8-bit dialect supports
  [ASM51 absolute segments](dialects.md#asm51-absolute-segments).
  Relocatable `SEGMENT`/`RSEG` declarations and OMF-51 files are unsupported.
- [Apollo 68080](classic-variants.md#apollo-ac68080) has selected AMMX, banked
  register and floating-point forms. Check the guide for the current subset.
- In the Z80 GNU dialect, use `.byte`, `.word` and `.space`. The 8-bit dialect
  also accepts `db`, `dw` and `ds`.

- The [AVRASM2 subset](avr.md#avrasm2) lacks floating-point expressions,
  overlapping origin ranges and AT94K memory partition selection.
  Listing directives and pragmas beyond the documented `AVRPART` fields
  have no effect.

## Unwind data and linking

- The [Arm ELF writer](elf.md#arm-exception-handling) accepts compact
  and generic unwind entries. The caller supplies the language-specific
  descriptors in `.handlerdata` and is responsible for their format.
- Check the [linker target table](linking.md#targets-and-entry-points)
  before using `--link`. Some object writers cover additional targets,
  including 32-bit PowerPC ELF and 32-bit Mach-O. See also the
  [APX and TLS limitations](linking.md#apx-references).

If rsasm accepts an instruction but emits a different operation, please
[report the source, target and expected semantics](https://github.com/KarpelesLab/rsasm/issues).
An ISA or ABI citation is especially useful when other tools disagree.
