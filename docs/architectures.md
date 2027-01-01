# Architectures and coverage

[Documentation](README.md) · [Project overview](../README.md)

## Processor selection

Run `rsasm --list-arch` to see the targets in your build. Pass a target
name to `-a`. The guides below cover aliases, source syntax, instruction
availability and processor-specific differences.

| Family | Example target names | Guide |
|---|---|---|
| MOS, Commodore, Hudson and WDC | `6502`, `65sc02`, `r65c02`, `65c02`, `65ce02`, `6502dtv`, `4510`, `45gs02`, `huc6280`, `65802`, `65816` | [6502 variants](retro-variants.md#6502-family) |
| Zilog, Intel, Sharp and Rabbit | `z80`, `i8080`, `i8085`, `gbz80`, `z180`, `rcm2k`, `rcm3k`, `rcm4k` | [Z80 variants](retro-variants.md) |
| Motorola, Hitachi, Turbo9 and Konami | `6800`, `6801`, `6803`, `68hc11`, `6809`, `6309`, `turbo9`, `konami2`, `konami2ext`, `68hc12` | [Motorola processors](motorola.md) |
| Atari Jaguar | `jaguar-gpu`, `jaguar-dsp` | [GPU and DSP](classic.md#atari-jaguar) |
| DEC | `pdp11` with EIS, FIS and FP11 | [PDP-11](classic.md#dec-pdp-11) |
| Sony and SunPlus | `spc700`, `unsp`, `unsp11` | [SPC700](classic.md#sony-spc700) and [μnSP](classic.md#sunplus-μnsp) |
| Virtual processors | `sweet16`, `tr3200` | [SWEET16](classic.md#apple-ii-sweet16) and [TR3200](classic.md#trillek-tr3200) |
| IA-32 and early Arm | `ia32`, `8086`, `80386`, `armv1` through `armv4`, `armv4t`, `thumbv4t` | [Processor profiles](classic-variants.md) |
| Motorola 68k and ColdFire | `68000` through `68060`, `68020,68881,68851`, `cpu32`, `68080`, `cfv2`, `cfv3`, `cfv4`, `cfv4e`, `mcf5475` | [Processor profiles](classic-variants.md) and [ColdFire models](../tools/vasm-check/coldfire.txt) |
| MIPS | `mips`, `mipsn32`, `mips64` and their little-endian variants | [MIPS ISA and ABI selection](mips.md) |
| IBM POWER and PowerPC | `power`, `ppc403`, `ppc405`, `ppc440`, `ppc460`, `ppc601`, `ppc750`, `ppc7400`, `ppc860`, `booke`, `e300`, `e500`, `ppcvle` | [Processor profiles](classic-variants.md) and [VLE](powerpc-vle.md) |

The first seven rows use the `retro` Cargo feature and produce
[flat images](usage.md#flat-images) or [VOBJ objects](vobj.md). See the
[vasm comparison programs](../tools/vasm-check) for runnable examples.
A CPU profile selects a set of encodings. It does not simulate hardware or
infer changes in runtime processor state.

## Instruction suite survey

The following counts cover the earlier comparison suites. The separate
processor-profile programs above are excluded from these counts.
One case can exercise several instructions. See [verification](verification.md)
for the ISA and ABI checks and [limitations](limitations.md) for known gaps.

| Target | Names | Checked against | Cases |
|---|---|---|---|
| x86-64, i386, i8086, with x87, MMX, 3DNow!, SSE–SSE4.2, SSE4a, AVX, AVX2, AVX-512 with every subset and FP16, AVX10.2, FMA4, XOP, BMI, AMX, CET, Key Locker, APX | `x86-64` `i386` `i8086` | GNU as, llvm-mc | 24999 |
| AArch64, with AdvSIMD (NEON), the cryptographic extensions, SVE and SVE2 up to SVE2.3, [SME and predicate counters](aarch64-sme.md), the exclusives and the LSE atomics, the floating-point atomics, pointer authentication, memory tagging, the CRC32 checksums, the unprivileged and unscaled accesses, the acquire-release pair, the condition-flag instructions, the memory copies and sets, compare-and-branch, the 64-byte accesses, the guarded call stack, transactional memory, the system instructions and literal pools | `aarch64` | llvm-mc, GNU as | 25222 |
| ARM A32 / Thumb, with VFPv4, NEON and [ARMv8 extensions](#armv8-extensions) | `arm` `thumb` | llvm-mc, GNU as | 3252 |
| [RISC-V RV32/RV64 I/E, M, A, F, D, Q, C, B, V and scalar extensions](riscv.md) | `riscv32` `riscv64` | llvm-mc | 614 |
| PowerPC 32-bit big-endian and 64-bit in both byte orders, with AltiVec, VSX, decimal floating point, [POWER8–10 system instructions, MMA and VSX AES](verification.md#powerpc) | `powerpc` `powerpc64` `powerpc64le` | llvm-mc, GNU as | 13008 |
| MIPS 32/64, both endians | `mips` `mipsel` `mipsn32` `mipsn32el` `mips64` `mips64el` | llvm-mc, GNU as | 921 |
| [SPARC V8 / V9](#sparc-data-relocations) | `sparc` `sparcv9` | llvm-mc, GNU as | 354 |
| m68k: 68000–68060, CPU32, 68881/68882, 68851, ColdFire, GNU and Motorola syntax | `m68k` `68000` … `68060` `cpu32` `5475` … | GNU as, vasm | 3791 |
| SuperH SH-1 to SH-4A, both endians | `sh` `shl` | GNU as | 1285 |
| Renesas RX (RXv1), GNU and CC-RX syntax | `rx` | GNU as | 649 |
| Renesas RL78, GNU and CC-RL syntax | `rl78` | GNU as | 532 |
| [TI MSP430 and MSP430X](msp430.md) | `msp430` `msp430x` `msp430xv2` | GNU as | 5560 |
| NEC/Renesas V850 and RH850, GNU and CC-RH syntax | `v850` `rh850` | GNU as | 567 |
| NEC 78K0, in CA78K0 syntax | `78k0` | AS | 1276 |
| [Microchip AVR](avr.md), GNU and AVRASM2 syntax | `avr` `avr1`–`avr6` `avrxmega2`–`avrxmega7` `avrtiny` | GNU as | 1940 |
| Zilog Z80, with the undocumented `IXH`/`IXL` forms, Zilog and GNU syntax | `z80` | GNU as, vasm | 2572 |
| MOS 6502, in ca65 syntax | `6502` | ca65, vasm | 555 |
| Intel 8080, in Intel mnemonics | `i8080` | AS | 278 |
| Intel 8051 (MCS-51), in Intel mnemonics | `8051` | AS, sdas8051 | 967 |
| [Intel 8052](dialects.md#intel-8051-and-8052) with Timer 2 | `8052` | AS | 453 |

The 8-bit targets are checked against the assemblers their source is written
for: cc65's ca65 for the 6502, GNU as and vasm for the Z80, and the Macro
Assembler AS for the 8080 — GNU as has no Intel mnemonics, and vasm's `RST`
takes a Zilog address — and for the 8051, AS and SDCC's sdas8051. Tests also
walk each complete opcode space and assert that exactly the documented
encodings exist. See [the 8-bit dialect](dialects.md#the-8-bit-dialect).

The 78K0's table was extracted from NEC's instruction manual, checked against
the byte counts in a second NEC manual, and cross-checked against MAME's
disassembler, which agrees on all but 18 forms where both manuals show MAME to
be wrong. CA78K0 itself is a proprietary Windows tool, but AS assembles the
family too, under the CPU name `78070`, so the table is checked against it
form by form and in random whole programs as well.

## Source and object formats

- AT&T and Intel syntax on x86, switchable mid-file; `.code16`/`.code32`/`.code64`
  and `.code16gcc`
- NASM source (`-d nasm`): its preprocessor (`%macro`, `%rep`, `%if`, `%define`,
  `%assign`, contexts, `%include`), `db`/`resb`/`times`/`equ`/`struc`, sections
  with attributes, `default rel`, and NASM's operand syntax and `wrt`
  relocations; see [Dialects](dialects.md)
- several targets in one file, switched with `.arch`; see
  [Multi-architecture files](multiarch.md)
- ELF relocatable objects, 32- and 64-bit, REL or RELA as each psABI requires,
  [VOBJ](vobj.md), flat binaries, and Intel HEX (`-f ihex`); a GOT load on one
  of the instruction forms a linker may rewrite into a direct reference takes
  the relaxable relocation GNU as gives it — `R_386_GOT32X`, or
  `R_X86_64_GOTPCRELX` and its REX, REX2 and extended EVEX forms
- ELF section groups and COMDAT selection, pointer arrays, explicit empty
  sections and address-significance tables. See [ELF objects](elf.md).

## Addressing, relocation and storage

- MIPS n32 and n64 use `$a4` through `$a7` for registers 8 through 11 and `$t0`
  through `$t3` for 12 through 15. Use `dli` for a 64-bit constant.
  In absolute n64 code `la` and `dla` build full-width addresses with
  `%highest`, `%higher`, `%hi` and `%lo`. Under `.set noat`, they use
  the destination alone where possible. n32 uses 32-bit pointers and
  address loads. Both ABIs use explicit relocation addends. n32 stores
  a composite relocation as consecutive ELF32 RELA entries at one offset.
- MIPS position-independent code, which reaches everything outside the object
  through a global offset table `$gp` points into: the operators `%got`,
  `%call16`, `%got_disp`, `%got_page`, `%got_ofst`, `%got_hi`, `%got_lo`,
  `%call_hi`, `%call_lo`, `%gp_rel` (also spelled `%gprel`) and `%neg`, and
  with them the rest of what GNU as's operand parser reads — `%half`, and
  `%higher` and `%highest` for the two fields above `%hi` that a 64-bit
  address needs — each in any 16-bit field, an instruction's own immediate or
  a memory operand's displacement; the nesting that composes them, which is
  grammar rather than a special case, since an n64 `r_info` holds three
  relocation types and `%hi(%neg(%gp_rel(f)))` fills all three; the `$gp`
  prologue directives, each the instruction sequence GNU as expands it to —
  `.cpload` and `.cprestore` in o32, `.cpsetup`, `.cpreturn` and `.cplocal`
  in n32 and n64, with the ones belonging to the other ABI read and ignored
  as both references read them. `-KPIC`, `-fPIC`, `.abicalls` and
  `.option pic2` enable position-independent code and set `EF_MIPS_PIC`.
  `.option pic0` disables it. In PIC mode, `la` loads an address from the
  GOT, `j symbol` becomes a PC-relative branch and `jal symbol` loads
  `$t9` before an indirect call. Local symbols use the GOT page and low
  half on o32. The new ABIs load the full address with `%got_disp`.
  An o32 `.cprestore` also makes the `jal` macro supply a delay-slot
  `nop` and reload `$gp`. An explicit `jalr` leaves both to the source.
  `.gpword` and `.gpdword` store a symbol's distance from `_gp` in four
  bytes or eight, which outside position-independent code are the plain
  absolute words GNU as makes them
- `x@SIZE` on x86, the size of a symbol rather than its address:
  `R_386_SIZE32`, `R_X86_64_SIZE32` and, in an eight-byte field,
  `R_X86_64_SIZE64`. A symbol the file defines and does not export has a size
  nothing can change afterwards, so GNU as works it out and writes the number
  with no relocation at all; that is what rsasm does, down to the `.size`
  given after the reference and the one a `.set` alias carries from the
  symbol it names
- thread-local storage: a symbol defined in a section carrying `SHF_TLS` is
  `STT_TLS` whatever a `.type` said, on every target; `.tdata` and `.tbss`
  are such sections whether the flag string or the built-in name says so, and
  `.tls_common` declares a thread-local common block. x86-64 and i386
  assemble the access models GNU as accepts for each — `@TLSGD`, `@TLSLD`,
  `@TLSLDM`, `@DTPOFF`, `@TPOFF`, `@NTPOFF`, `@GOTTPOFF`, `@GOTNTPOFF`,
  `@INDNTPOFF`, `@TLSDESC` and `@TLSCALL` — in code and in data, each only in
  the instruction forms a linker knows how to rewrite. AArch64 does the same
  with its operators: the local-exec and local-dynamic offsets (`:tprel_g2:`
  to `:tprel_g0_nc:`, `:tprel_hi12:`, `:tprel_lo12:`, `:tprel_lo12_nc:` and
  the `:dtprel_*:` twins), initial exec (`:gottprel:`, `:gottprel_lo12:`,
  `:gottprel_g1:`, `:gottprel_g0_nc:`), general and local dynamic
  (`:tlsgd:`, `:tlsgd_lo12:`, `:tlsldm:`, `:tlsldm_lo12_nc:` and their
  move-wide forms), TLS descriptors (`:tlsdesc:`, `:tlsdesc_lo12:`,
  `:tlsdesc_off_g1:`), the `.tlsdesccall`, `.tlsdescadd` and `.tlsdescldr`
  marks, and `.xword %dtprel(sym)`, each on the instructions GNU as takes it
  on; none has an ILP32 form here, since the backend writes LP64 objects
  only. ARM and Thumb assemble GNU as's — `(TLSGD)`, `(TLSLDM)`, `(TLSLDO)`,
  `(GOTTPOFF)`, `(TPOFF)` and `(TLSDESC)` in data, with the distance from the
  `add` a compiler writes after them, `bl sym(tlscall)`, and the
  `.tlsdescseq` mark on the instructions of a descriptor sequence. PowerPC
  assembles them for both word sizes: `@tprel` and `@dtprel`
  with every half the object has (`@l`, `@ha`, `@higher`…), their DS forms
  and, on POWER10, the 34-bit field; the GOT entries `@got@tprel`,
  `@got@dtprel`, `@got@tlsgd` and `@got@tlsld` and their halves, with the
  prefixed `@got@…@pcrel` forms. Data directives accept `@dtpmod`, `@tprel`
  and `@dtprel` in a pointer-sized or wider field. A wider field has zero
  padding above the relocation. The markers that cover no field include
  `add rD, rA, sym@tls` (and `@tls@pcrel`) on the instructions that take it and the
  `(sym@tlsgd)` or `(sym@tlsld)` argument of `bl __tls_get_addr`, which comes
  out as a relocation ahead of the call's own. RISC-V has the four models the
  psABI names, in RV32 and RV64: local exec (`%tprel_hi`, `%tprel_lo` and the
  `%tprel_add` that marks the `add` of the thread pointer), initial exec
  (`%tls_ie_pcrel_hi`), general dynamic (`%tls_gd_pcrel_hi`) and descriptors
  (`%tlsdesc_hi`, `%tlsdesc_load_lo`, `%tlsdesc_add_lo` and the
  `%tlsdesc_call` mark on the `jalr`), each `auipc` form completed by the
  same `%pcrel_lo(label)` an ordinary PC-relative pair takes, with
  `la.tls.ie` and `la.tls.gd` expanding to such a pair; there is no
  thread-local modifier in a RISC-V data word, since GNU as has none. MIPS
  reads the seven operators
  GNU as has, in o32, n32 and n64 alike and in any 16-bit field: `%tlsgd` and
  `%tlsldm` for the GOT entries `__tls_get_addr` is given, `%gottprel` for
  the one initial exec reads, `%dtprel_hi`/`%dtprel_lo` for an offset within
  a module's block and `%tprel_hi`/`%tprel_lo` for one from the thread
  pointer; an n64 `r_info` holds one of them and leaves its other two types
  `R_MIPS_NONE`, which is what both references compose. Its four data
  directives are there too — `.dtprelword` and `.tprelword` for a four-byte
  offset, and `.dtpreldword` and `.tpreldword` for an eight-byte one.
  llvm-mc provides the reference for `.tpreldword`.
  SPARC reads the eighteen operators its GNU as reads, the same in V8 and
  V9: the local-exec halves `%tle_hix22()` and `%tle_lox10()`, initial
  exec's `%tie_hi22()` and `%tie_lo10()`, general dynamic's `%tgd_hi22()`
  and `%tgd_lo10()`, and local dynamic's `%tldm_hi22()`, `%tldm_lo10()`,
  `%tldo_hix22()` and `%tldo_lox10()`, each of which names a step of a model
  rather than a part of a value and so goes in whichever field the
  instruction has; and the eight
  that fill no field at all and are written after the last operand —
  `%tie_ld()`, `%tie_ldx()`, `%tie_add()`, `%tgd_add()`, `%tldm_add()`,
  `%tldo_add()`, and `%tgd_call()` and `%tldm_call()`, which take the place of
  the displacement of the `call __tls_get_addr` they mark instead of sitting
  beside it, since the linker finds the function by name. On every target a
  thread-local model on a symbol defined outside a thread-local section is
  refused, as GNU as refuses it
- a relocation modifier the target has no relocation for is refused, in an
  instruction operand as well as in a data directive, rather than relocated
  as if it were not written: `movl x@FOOBAR(%rip), %eax` is an error, where
  writing the plain `R_X86_64_PC32` would have been a different program

## Object writers and directives

- PE/COFF relocatable objects for x86-64, i386 and ARM64 (`-f coff`, or NASM's
  `-f win64` and `-f win32`): COMDAT sections, weak externals, `.def`, `.rva`,
  `.secrel32` and `@IMGREL`, x86-64 and ARM64 unwind data from `.seh_*`,
  i386 SafeSEH and DWARF. CodeView supports file and line tables,
  inline sites, variable locations and i386 frame data. See [PE/COFF](coff.md).
- Mach-O relocatable objects for x86-64, i386, ARMv7 and arm64 (`-f macho`, or a
  Darwin triple such as `-a arm64-apple-macos`), with Darwin's section, symbol
  and data-in-code directives and its `__DWARF` segment. See [Mach-O objects](macho.md).
- branch relaxation, alignment, `.org`, symbol arithmetic, conditionals
- [GNU macros](dialects.md#gnu-as) with defaults, `:req`, `:vararg`, `.altmacro`,
  `LOCAL`, `.rept`, `.irp`, `.irpc`, `.exitm` and `.purgem`
- DWARF: line tables from `.file` and `.loc`, versions 2 to 5, call frame
  information from `.cfi_*` in `.eh_frame` or `.debug_frame`, and `-g` to
  describe the assembly source itself, in ELF, PE/COFF and Mach-O objects
  alike; see [Debug information](debug.md)
- each target's own comment syntax, so ARM's `@`, AArch64's `//` and SPARC's
  `!` work, and `#` stays an immediate prefix where it is one

## Instruction sets

- the x86 instruction-set extensions both GNU as and llvm-mc assemble: AVX-512
  and all its subsets (BW, DQ, CD, IFMA, VBMI, VBMI2, VNNI, BITALG, VPOPCNTDQ,
  VP2INTERSECT, BF16, FP16, ER, PF) with writemasks, `{z}`, `{1toN}`, rounding
  and disp8\*N at every tuple type, AVX10.2, the VEX additions (F16C, FMA,
  GFNI, VAES, VPCLMULQDQ, SHA, SHA512, SM3, SM4, AVX-VNNI, AVX-IFMA,
  AVX-NE-CONVERT, AVX-VNNI-INT8/16), FMA4 and XOP, BMI1/2, TBM, LWP,
  [AMX and Xeon Phi register groups](x86.md#tiles-and-register-groups), CET,
  Key Locker, [virtualization and enclaves](x86.md#virtualization-and-enclaves),
  [MPX and PadLock](x86.md#mpx-and-padlock), [MSR instructions](x86.md#model-specific-registers) and APX with `r16`-`r31` under the
  REX2 prefix, the new destination register, `{nf}`, `ccmp`/`ctest` with their
  `{dfv=...}` mask, `cfcmov`, `setzu`/`imulzu`, the paired and hinted pushes
  and `jmpabs`; the named compare predicates (`vcmpneq_oqps`, `vpcmpnltuq`),
  AT&T length spellings (`vcvtpd2psx`) and [encoding pseudo-prefixes](x86.md)
- ARM, Thumb and AArch64 accept `name .req register` and `.unreq name`.
  Use the unqualified register in the definition. For example, after
  `acc .req v3`, write `acc.4s` in an AArch64 vector operation. An alias
  can refer to an earlier alias and keeps the register it named at the
  time of definition. Unless removed first, an existing alias keeps its
  value and a conflicting definition produces a warning.
- ARM and Thumb as GNU as assembles them: literal pools (`ldr r0, =x`,
  `.ltorg`) down to the four-byte slots GNU as keeps them in -- the byte and
  halfword loads take an entry as well, `vldr d0, =x` takes two slots and
  aligns the pool to eight, that eight-byte entry taking a difference of
  labels GNU as's parser folds to a number as readily as a written one, and a
  number a `mov`, `mvn`, `movw`, `vmov.i64`, `vmov.f32` or `vmov.f64` can
  hold is moved instead of loaded --
  the PC-relative loads that name a label rather than a pool entry
  (`ldr r0, label`, the byte, halfword, doubleword and preload forms, and in
  ARM state the stores as well), which in Thumb pick between a 16-bit form
  reaching a word-aligned label 1020 bytes ahead and a 32-bit one reaching
  4095 bytes either way,
  `adr` and `adrl`, `it` blocks -- written, or made up for a conditional
  instruction that has none of its own as `-mimplicit-it` asks, each
  instruction after the first widening the `it` it joins --
  `.thumb_func`, `.thumb_set` and calls between
  the two instruction sets, the position-independent operands
  (`.word sym(GOT)`, `(GOTOFF)`, `(GOT_PREL)`, `(PLT)`, `(SBREL)`,
  `(TARGET1)`, `(TARGET2)`,
  `.word _GLOBAL_OFFSET_TABLE_`, `bl sym(PLT)`, and
  `movw`/`movt` with `:lower16:` and `:upper16:`, absolute or measured
  against a label), the thread-local ones (`.word sym(TLSGD)` and the other
  access models, `bl sym(tlscall)` and `.tlsdescseq`), `$a`/`$t`/`$d`
  mapping symbols, and the
  `.ARM.attributes` section the linker reads to decide what the program may
  contain — without it GNU ld assumes the oldest architecture and routes
  every interworking call through a veneer; the whole
  ARMv7-A/R/M instruction set with the security, virtualization and divide
  extensions, and with it the floating-point unit up to VFPv4 and NEON --
  the vector arithmetic over `d` and `q` registers, the shifts, the widening
  and narrowing forms, scalars and lanes, `vmov`'s modified immediate with
  the `cmode` GNU as picks for it, [floating-point constants](#arm-floating-point-constants),
  `vldm`/`vstm`/`vpush`/`vpop`, and the
  `vld1`-`vld4` and `vst1`-`vst4` structure transfers with their lists,
  alignments and lane indices; and the `.ARM.attributes` GNU as writes into
  every ARM object, without which `objdump` disassembles it against a default
  CPU -- with `.arch`, `.cpu`, `.fpu`, `.arch_extension`, `.object_arch` and
  `.eabi_attribute` to change it
- AArch64 the same way: literal pools (`ldr x0, =0x123456789`, `ldr w0, =sym`,
  `.ltorg`, `.pool`) with `$x`/`$d` mapping symbols, and the system
  instructions with every operand name GNU as knows — `dc`, `ic`, `at`,
  `tlbi`, `sys`/`sysl`, [1,619 named registers and 12 PSTATE fields](#aarch64-system-registers).
  The 128-bit `mrrs` and `msrr` instructions take an even X register followed
  by its neighbour, including `x30, xzr`. `sysp` and `tlbip` also accept
  `xzr, xzr` and allow an implied second register. `sysp` can omit both.
  Select `+d128` for the pair operations, `+brbe` for `brb iall` and `brb inj`,
  `+gcie` for `gic`, `gicr` and `gsb`, or `.arch armv8-r` for `dfb`.
  Mapping symbols are an ELF convention, so a COFF or Mach-O object has none
  of them, and nothing raises a section's alignment for them there
- what the target selected *has*, on both ARM and AArch64: every
  architecture, CPU, unit and extension name GNU as knows, through `.arch`,
  `.cpu`, `.fpu` and `.arch_extension` or `-march=`, `-mcpu=` and `-mfpu=`,
  deciding which instructions assemble as well as what the object says. An
  `.arch armv4t` refuses a `clz`, an `.arch armv5te` an `sdiv`, and an
  `.arch armv8-a+nolse` an AArch64 `casp`, each naming what it would take.
  Each backend's own feature set and test are GNU as's -- any bit in common
  on ARM, every bit on AArch64 -- and each instruction's is the one its own
  row of binutils' tables carries; `src/arch/arm/cpu.rs` and
  `src/arch/aarch64/cpu.rs` say where every number comes from. With nothing
  selected the target is what the differential harnesses run the references
  as: `-march=armv7ve -mfpu=neon-vfpv4` on ARM, and ARMv9.5-A with every
  extension on AArch64
- the whole 680x0 family as GNU as knows it: the 68881/68882 FPU with float
  immediates in every size (`#1.5` in Motorola source, `#0r1.5` in GNU's), the
  68851 and on-chip MMUs, `cas2`, `callm`, `move16`, CPU32 and ColdFire,
  chosen by GNU as's CPU names (`-a 68040`, `.arch 5475`, `.arch 68000,68881`),
  with what the chosen CPU lacks refused by a message naming what it needs;
  the nine `@` suffixes an operand takes, which are `m68k-parse.h`'s
  `enum pic_relocation` -- the position-independent `@GOT`, `@PLT`, `@GOTPC`
  and `@PLTPC` and the thread-local `@TLSGD`, `@TLSLDM`, `@TLSLDO`, `@TLSIE`
  and `@TLSLE` -- each relocated by the width of the field the operand
  landed in, and `@TLSLDO` in a `.long`, which is the one data directive GNU
  as reads a suffix in; and a `:b`, `:s`, `:w` or `:l` displacement size,
  the byte one going in a brief extension word where the operand has one and
  widening to a word where it does not
- AVR as `avr-elf-as` assembles it: each core's own instruction set, chosen
  by family (`avr5`) or by device (`atmega328p`) with `-a` or `.arch`; the
  `lo8()`/`hi8()`/`pm()`/`gs()` modifiers in instructions and data; and
  objects prepared for linker relaxation, with every branch relocated, local
  labels in the relocations, `EF_AVR_LINKRELAX_PREPARED` in `e_flags`, and
  `.align` and `.org` in code recorded in `.avr.prop`

## Target metadata and relaxation

- MIPS writes the floating-point ABI to `.MIPS.abiflags` and GNU
  attribute 4. The `.module` options include `fp=32`, `fp=64`, `fp=xx`,
  `softfloat`, `hardfloat`, `singlefloat`, `doublefloat`, `oddspreg` and
  `nooddspreg`. An explicit `.gnu_attribute 4, value` overrides the ABI
  byte in both places. A zero value suppresses the GNU tag.
- the sections a reference writes into every object of its own accord, which
  say what a linker and a loader may do with it: ARM's `.ARM.attributes`,
  RISC-V's `.riscv.attributes` (the ISA string, and `.attribute` to change
  it), MIPS's `.reginfo` or `.MIPS.options` with the register masks and its
  `.MIPS.abiflags` (which `.module` changes), V850's `.note.renesas`,
  MSP430's `.MSP430.attributes`, and the `.gnu.attributes` that
  `.gnu_attribute` asks for, which on PowerPC is where the floating-point ABI
  is recorded
- MSP430 objects as GNU as writes them for a linker that relaxes code: every
  reference from code relocated, differences of code labels as
  `R_MSP430_SYM_DIFF` pairs (in the line table too), the `.MSP430.attributes`
  section and the `__crt0_*` references. Polymorphic branches such as
  `beq`, `bgt` and `jump` support [assembly-time relaxation](msp430.md#assembly-time-relaxation)
- RISC-V objects likewise: linker relaxation is on as GNU as has it, so an
  `R_RISCV_RELAX` marks every relocation a linker may rewrite — the two halves
  of an address, the `call` pair, the local-exec and descriptor thread-local
  sequences, and the GOT reference `la` and `lga` expand to, though not one
  the source wrote itself with `%got_pcrel_hi`, which is read here too — an
  `R_RISCV_ALIGN` hands an alignment in code to the linker with the padding it
  may delete, and a reference to a label in the same section is relocated
  rather than resolved, since the linker may shorten what lies between. So is
  a *difference* of two labels with something shortenable between them: an
  `R_RISCV_ADD`/`R_RISCV_SUB` pair at the field, chosen by its width, an
  `R_RISCV_SET_ULEB128`/`R_RISCV_SUB_ULEB128` pair in a `.uleb128`, and the
  same in the line table's address advances, the `.eh_frame` and
  `.debug_frame` advances (`R_RISCV_SET6` and its relatives) and the ranges a
  frame table and `.debug_aranges` record. A difference across code nothing
  can shorten is folded, as llvm-mc folds it. Start with `-mno-relax` to
  disable linker relaxation. The compressed instruction set remains enabled.
  Use `-fpic` or `-fPIC` to have `la` load the address from the GOT. The
  defaults are `-mrelax` and `-fno-pic`. Within the source, `.option relax`,
  `.option norelax`, `.option pic` and `.option nopic` override those settings.
  `.option push` and `.option pop` save and restore both settings and the
  compressed instruction mode.
- diagnostics with source snippets that name the real limit, and assembly that
  continues past the first error

## Compatibility choices

The architecture and ABI define the required result. Assemblers can make
different choices about syntax, padding and metadata within those rules.
The following conventions matter when comparing object files.

- **Which references are left to the linker.** A PC-relative reference to a
  global or weak symbol is relocated even when the symbol is in the same
  section, since the linker may bind the name elsewhere; a local one, or a
  local `.set` alias of a global one, is resolved. That is what both
  references do on nearly every target. The exceptions follow GNU as for
  x86, m68k, SuperH, RL78, AVR, MSP430 and RISC-V (a jump GNU as relaxes to a
  global symbol is resolved on x86; only weak symbols are left to the linker on
  m68k; nothing in the same section is on SuperH and RL78; and everything is
  on AVR, MSP430 and, once relaxation is on, RISC-V, whose linkers may delete
  code between a branch and its target). The distance as written still picks
  the instruction on RISC-V, as it does in both references, and is no longer
  range-checked, since it is not the distance the linker will write; the field
  is left empty, as llvm-mc leaves it and as every relocated field here is,
  where GNU as fills it in for a reader's benefit. Such a reference names the
  label rather than its section plus an offset, as both references name it:
  a linker that deletes bytes moves the label and adjusts the symbol, and
  would leave an offset into the section behind. On ARM GNU as is followed for
  whole objects: a `bl` to a local label is resolved, and made a `blx` where
  the label is a Thumb function, where llvm-mc relocates every `bl`.
- **Default section alignment.** Sections start with the alignment the
  reference gives them: 16 for MIPS `.text`, `.data` and `.bss` (llvm-mc; GNU
  as aligns only `.text`, to 4), 4 for `.text` on PowerPC and SPARC and for
  every executable section on AArch64 (llvm-mc; GNU as gives 1, or aligns
  once an instruction is assembled), on ARM what GNU as gives (a section is
  aligned by the first instruction in it, to 4 for ARM and 2 for Thumb), 2 or 4 for RISC-V `.text` depending on
  compressed instructions, 4 for m68k `.text`, `.data` and `.bss`, and 1
  otherwise, including on x86, where GNU as is followed and llvm-mc's `.text`
  is 4.
- **The build attributes.** The section a reference writes of its own accord
  is the one that reference's, and where they differ so does rsasm: ARM's
  `.ARM.attributes` is GNU as's, which llvm-mc does not write at all unless
  the source asks for one, and MIPS's `.reginfo` and `.MIPS.abiflags` are
  llvm-mc's: GNU as writes the same `.MIPS.abiflags`, a `.reginfo` without
  `SHF_ALLOC` and an extra floating-point tag in `.gnu.attributes`.
  The MIPS tests in `tools/xas-diff` check that tag against GNU as.
  The two assemblers also work the register masks out differently
  where the floating-point file is 32 bits wide and a double therefore fills
  a register pair: llvm-mc counts the pair for each operand that holds a
  double, and GNU as counts it for every floating-point operand of any
  instruction with a double-precision form, so they part company on
  `cvt.d.s` and the other mixed conversions. rsasm counts what llvm-mc
  counts. RISC-V's `.riscv.attributes` is the same in both.
  `tools/mc-diff` leaves `.ARM.attributes` out of its comparison for that
  reason, and `tools/xas-diff` compares it.
- **Common blocks, and symbols only a directive names.** On every ELF
  target GNU as is followed, since it is the assembler a GNU toolchain runs
  and aligning less than it does can misalign what the linker places. A
  `.comm` or `.tls_common` that names no alignment (or 0) is aligned to its
  size rounded up to a power of two, at most 16, where llvm-mc aligns it to
  1. In GNU syntax, `.lcomm` and a `.comm` following `.local` reserve storage
  in `.bss` subsection 1, after all plain `.bss` data. Local `.tls_common`
  follows the same rule and keeps its TLS type. Local x86-64 `.largecomm`
  uses `.lbss` subsection 1. `.lcomm` aligns an object to 8, 4 or 2 by
  its size (to 8 whatever the size on PowerPC). AVR, MSP430 and Z80 pack
  local blocks without alignment. A name only `.type`, `.size`,
  `.globl`, `.local` or a visibility mentions is written as a global
  undefined symbol, and one only `.weak` mentions is left out, even after a
  `.globl`, which leaves it weak; llvm-mc keeps the weak one, leaves out the
  one only `.size` names, makes the `.local` one local, and refuses `.globl`
  after `.weak`. The NASM dialect keeps an `extern` nothing refers to out of
  the object, as NASM does. Mach-O and COFF objects follow llvm-mc here,
  as they do elsewhere: a common block's alignment is Darwin's power of two
  in the one and makes the block larger in the other, and `.lcomm` packs
  `.bss` in both, where the mingw GNU as aligns by size as on ELF.
- **ARM's thread-local fields.** GNU as is followed. Against a variable
  defined in the object, `x(TLSLDO) + n` leaves the variable's offset in the
  field as well as `n`, which GNU ld then counts twice, and `x(TLSLDM) + n`
  leaves zero where `n` is that offset; a Thumb `bl x(tlscall)` has a
  displacement of zero; and `.tlsdescseq` in Thumb code writes
  `R_ARM_THM_TLS_DESCSEQ`. llvm-mc writes `n` alone, the usual -4, and
  `R_ARM_TLS_DESCSEQ`.
- **m68k floating-point immediates.** Both references write a single or
  double precision `#1.5` the same way. An extended-precision one GNU as 2.47
  writes without the 16 zero bits of the 68881 format — its own `.extend`
  directive and disassembler have them — and a packed-decimal one it refuses;
  vasm writes both correctly, from a C `double`, and so does rsasm. The m68k
  backend follows GNU as otherwise.

## Literal ARM, Thumb and AArch64 instructions

Use `.inst` for the encoding of an instruction. It accepts one or more
comma-separated constants and switches ELF mapping symbols back to code.
In ARM and AArch64 modes each constant emits one 32-bit word. In Thumb mode `.inst`
infers the size from the opcode. Use `.inst.n` for a 16-bit encoding and
`.inst.w` for a 32-bit encoding when the size would be ambiguous.

```asm
.arm
.inst 0xe1a00000
.thumb
.inst 0xbf00, 0xf0008000
```

Write a Thumb-2 instruction with its first halfword in the high bits.
Each constant consumes one slot of an active IT or VPT block.

## ARM floating-point constants

Scalar `vmov.f32 s0, #1.0` and `vmov.f64 d0, #0.5` take the 256 values
representable by the VFP immediate field. Each value is a signed multiple
of a power of two, with a significand from 16/16 through 31/16 and an
exponent from −3 through 4. The vector forms `vmov.f32 d0, #1.0` and
`vmov.f32 q0, #-2.5` broadcast a decimal constant across all lanes. They
also accept `#0.0` and `#-0.0` via integer moves. Scalar `vcmp` and
`vcmpe` accept positive zero.

The scalar forms follow GNU as in accepting an integer such as `#1` or
binary32 bits such as `#0x3f800000` for the same value. Use the older
`fconsts s0, #0x70` or `fconstd d0, #0x70` spelling to specify the encoded
eight-bit field directly. For other constants, load the bit pattern from
a literal pool with `vldr s0, =0x3dcccccd`.

### Register banks and literal loads

A D16 unit such as `.fpu vfpv3-d16` provides `s0` through `s31` and
`d0` through `d15`. A D32 unit also has `d16` through `d31`. Register
lists in `vldm`, `vstm`, `vpush` and `vpop` can transfer up to 32 S
registers or 16 D registers. A list of Q registers denotes consecutive
pairs of D registers, so `vpush {q0-q7}` and `vpush {d0-d15}` are equivalent.

A `vldr` with an `=expr` operand uses a move instruction when the selected
unit can encode the value directly. This requires NEON for `vmov.i64` and
VFPv3 or later for a scalar floating-point move. Otherwise the load uses
a literal pool. A target with `.fpu softvfp` rejects both forms of `vldr`.

## ARMv8 extensions

The `arm` and `thumb` targets start with ARMv7VE and `neon-vfpv4`.
Select features separately for the core and floating-point unit.

```asm
.arch armv8-a
.arch_extension crc
.fpu neon-fp-armv8
crc32w r0, r1, r2
vrintn.f32 q0, q1
vcvta.s32.f64 s0, d1
vselge.f32 s0, s1, s2
```

The command-line equivalent is `-march=armv8-a+crc -mfpu=neon-fp-armv8`.
The CRC extension provides `crc32b`, `crc32h`, `crc32w` and their Castagnoli
variants. An ARMv8 floating-point unit adds `vrint*`, `vcvta`, `vcvtn`,
`vcvtp`, `vcvtm`, `vmaxnm`, `vminnm` and the scalar select instructions
`vseleq`, `vselvs`, `vselge` and `vselgt`. The single-precision
`fpv5-sp-d16` unit supports the scalar single-precision forms. Use
`fp-armv8` for double precision and `neon-fp-armv8` for SIMD forms.
The `crypto-neon-fp-armv8` unit also accepts the ARMv8 AES, SHA and
`vmull.p64` instructions.

### Half precision

For ARMv8.2-A half-precision arithmetic, select `.arch armv8.2-a` and
`.arch_extension fp16`. The extension applies to scalar S registers and
NEON D or Q vectors. The selected floating-point unit must also support
the operation. For widening fused multiply-add and multiply-subtract,
`fp16fml` includes `fp16` and enables `vfmal.f16` and `vfmsl.f16`.

```asm
.arch armv8.2-a
.arch_extension fp16fml
.fpu neon-fp-armv8
vmov.f16 s0, #1.0
vldr.16 s1, [r2, #-2]
vadd.f16 q0, q1, q2
vfmal.f16 q3, d4, d5[2]
```

On S registers, `vldr.16` and `vstr.16` take even offsets from −510 to
510 bytes. A D register retains its ordinary doubleword transfer. Literal
loads such as `vldr.16 s0, =0x3c00` use four-byte pool entries and load the
halfword at the entry's address.

## Thumb M-profile registers

See [ARMv8-M and ARMv8.1-M](armv8-m.md) for processor selection,
low-overhead loops, branch future, conditional selection, CDE and
MVE integer and floating-point vectors.

M-profile targets such as `-a thumb -mcpu=cortex-m4` use `mrs` and `msr`
with M-profile register names. The selection also applies after a
`.cpu` or `.arch` directive in Thumb code.

```asm
.arch armv7e-m
mrs r0, ipsr
msr primask, r1
msr apsr_nzcvqg, r2
```

The application status register accepts a flag mask on writes. A mask
containing `g` needs the DSP extension. ARMv7-M and later Mainline cores
support `basepri`, `basepri_max` and `faultmask`. ARMv8-M adds stack
limits and nonsecure register banks such as `msp_ns`. The nonsecure
limit and priority registers require Mainline. Selecting the
`pacbti` extension on ARMv8.1-M Mainline enables the `pac_key_p_*`
and `pac_key_u_*` register names.

ARMv8-M adds `sg`, `bxns`, `blxns` and the `tt`, `tta`, `ttt` and `ttat`
address tests. Mainline also accepts `vlstm` and `vlldm`. ARMv8.1-M
Mainline supports `vmrs` and `vmsr` with `fpcxt_s` and `fpcxt_ns`, plus
`fpscr_nzcvqc`, `vpr` and `p0` when the floating-point unit or MVE
is available.

The ARMv8.1-M hint encodings for `bti`, `pac`, `aut` and `pacbti` are
available on Mainline even without PACBTI. The three-register instructions
`pacg`, `autg` and `bxaut` require the extension.

```asm
.arch armv8.1-m.main
.arch_extension pacbti
pacbti r12, lr, sp
aut r12, lr, sp
bx lr
```

## AArch64 system registers

Use `.arch`, `.cpu`, `-march=` or `-mcpu=` to check register names against
a particular architecture. Without a profile selection, rsasm accepts both
A-profile and R-profile register names. Extension switches still apply.

```asm
.arch armv8.4-a+memtag
mrs x0, rgsr_el1
msr tco, #1
mrs x1, dit
msr dit, #0
```

Both paths to a PSTATE field require the same feature. UAO requires
Armv8.2-A, DIT requires Armv8.4-A and ALLINT requires Armv8.8-A.
Use `+brbe` for branch record buffer registers. The 128-bit register
instructions check the named register as well as the instruction.
For example, `mrrs x0, x1, rcwmask_el1` needs both `+d128` and `+the`.

The raw form `mrs x0, s3_0_c1_c0_5` selects the five encoding fields
directly. It can address an implementation-specific register without
using a name. The assembler cannot establish runtime privilege levels
or trap configuration. Check the register description in
[Arm DDI 0487](https://developer.arm.com/documentation/ddi0487/latest/).

## SPARC data relocations

For `sparcv9`, choose the ELF memory model with `-TSO` (total store order,
the default), `-PSO` (partial store order) or `-RMO` (relaxed memory
order). The last choice sets the low two bits of `e_flags`. These options
describe ordering requirements to the linker and do not insert barriers.

On both SPARC targets, use `.uahalf`, `.uaword` and `.uaxword` to store
2-, 4- and 8-byte fields at arbitrary addresses. An absolute symbol
reference requests `R_SPARC_UA16`, `R_SPARC_UA32` or `R_SPARC_UA64` even
at an aligned offset. A packed structure can start anywhere after linking.

Both `sparc` and `sparcv9` accept explicit ELF relocation operators.
Write the operator around one symbol and an optional constant addend.
The suffix must match the field width in bits.

```asm
.word  %r_disp32(target+4), %r_plt32(func)
.xword %r_tls_dtpoff64(thread_variable)
```

| Operator | Bits | Value |
|---|---|---|
| `%r_disp` | 8, 16, 32, 64 | Symbol plus addend minus address of this field |
| `%r_plt` | 32, 64 | Address of the procedure linkage table entry plus addend |
| `%r_tls_dtpoff` | 32, 64 | Offset in the module's TLS block plus addend |

Explicit displacement relocations survive in an ELF object even for
local labels in the same section. In flat output, displacements are
signed, PLT references resolve to the function itself and TLS offsets
require a linker. See the [SPARC ELF relocation tables](https://docs.oracle.com/cd/E26505_01/html/E26506/chapter6-54839.html).

### Position-independent SPARC code

Use `-KPIC`, `-K PIC` or `-fPIC` for position-independent code on
both SPARC targets. Use `-fno-pic` to restore absolute addressing.
The last setting wins. These switches leave the V9 memory model unchanged.

With PIC enabled, `%hi` and `%lo` on `_GLOBAL_OFFSET_TABLE_` compute
the distance to the table. On other symbols they compute the offset of
the symbol's entry within that table. A plain 13-bit symbolic immediate
uses `R_SPARC_GOT13`. Calls that require relocation use `R_SPARC_WPLT30`.
Local calls in the same section still resolve directly. TLS operators,
data directives, numeric constants and differences within a section
retain their usual meaning. A flat image cannot supply a GOT entry.

### SPARC V9 address construction

Use `setuw value, %o0` (or `set`) for a zero-extended 32-bit
value and `setsw value, %o0` for a sign-extended one. For example,
`set 0xffffffff, %o0` clears the high 32 bits on V9 and
`setsw 0xffffffff, %o0` sets them. Both forms accept a 32-bit bit
pattern written as a signed or unsigned number.

`setx value, %g1, %o0` loads a full 64-bit value. Here `%g1` is the
temporary and `%o0` is the destination. When the sequence needs a
temporary, use a writable register distinct from the destination.
A symbolic `setx` loads an absolute address through four relocations.
In PIC code use a GOT load for symbols. These instructions can expand
to several words, so keep them out of delay slots. See the
[SPARC V9 manual](https://sparc.org/technical-documents/), table 37.

For a 64-bit address, build its upper 32 bits with `%hh` and `%hm`,
then build the lower 32 with `%lm` and `%lo`. The manual’s `%uhi`
and `%ulo` spellings are aliases for `%hh` and `%hm`. Each pair supplies
a 22-bit `sethi` operand and a 10-bit immediate.

```asm
sethi %hh(object), %o0
or    %o0, %hm(object), %o0
sllx  %o0, 32, %o0
sethi %lm(object), %o1
or    %o1, %lo(object), %o1
or    %o0, %o1, %o0
```

For an unsigned 44-bit address, use `%h44` and `%m44`, shift the result
left by 12 and OR in `%l44`. For the top 4 GiB of the address space use
`sethi %hix(object), %o0` followed by `xor %o0, %lox(object), %o0`.
Each form accepts constants or a symbol plus an addend.

### SPARC V9 registers and synchronization

V9 supports named state registers such as `rd %pc, %o7`, and privileged
access through `rdpr` and `wrpr`. For example, `rd` reads `%tick` and
`wrpr` writes it. The output can still trap at runtime if the caller
lacks permission. See [SPARC V9](https://sparc.org/technical-documents/)
Appendix A for instruction fields and access rules.

Use `membar #LoadLoad | #LoadStore` or an integer mask from 0 to 127.
`cas` and `casx` select the primary address space. The `casl` and
`casxl` aliases select its little-endian counterpart. For an explicit
address space, use `casa [%g1] #ASI_P, %g2, %g3` or
`casxa [%o0] %asi, %o1, %o2`. The address must be one register.

In V9 ELF, declare global register usage for `%g2`, `%g3`, `%g6` or `%g7`.

```asm
.register %g2, #scratch
.register %g3, #ignore
.register %g6, app_context
```

The [ELF register symbol](https://docs.oracle.com/cd/E26505_01/html/E26506/chapter6-79797.html#chapter7-25)
holds the register number in `st_value`. Scratch registers have a zero
string index. An ignored register emits no symbol. You can repeat a
declaration with the same meaning.
