# Limitations

[Documentation](README.md) · [Project overview](../README.md)

Coverage varies by architecture and dialect. Check the [target list](architectures.md)
and the relevant format guide before using compiler-generated input.

## Source and object formats

- in NASM source: the multi-pass immediate-size optimizer for a value known
  only after layout, so `mov r64, len` where `len` is a label difference stays
  the sign-extending form rather than NASM's shorter 32-bit load (a constant or
  a symbol is optimized); x87, `enter`, far direct `jmp`/`call seg:off`, `[rip]`
  addressing (NASM uses `[rel]`), the `..gotpc`/`..gotoff`/`..tlsie` `wrt`
  targets and 16-bit object formats
- in CC-RL and CC-RH source: bit symbols, `$label`/`%label` gp- and
  ep-relative references, `STARTOF`/`SIZEOF`, and CC-RL's `HIGH`/`LOWW` of a
  relocatable label (all refused with the reason)
- in CC-RX source: `.FLOAT`/`.DOUBLE`, `.RVECTOR`, the `.LEN`/`.INSTR`/`.SUBSTR`
  string functions, `SIZEOF`/`TOPOF`, `__PID_REG`, big-endian sections, and
  bit length specifiers that ask for a longer form than the shortest (all
  refused with the reason)
- in PE/COFF objects: the CodeView directives that describe more than line
  and file information. `.cv_inline_site_id` and `.cv_inline_linetable`
  describe an inlined call site, whose rows belong to the caller's table at
  the call site's own position and are encoded as binary annotations;
  `.cv_def_range` says where a local variable lives; the `.cv_fpo_*` family
  describes an i386 frame in a `DEBUG_S_FRAMEDATA` subsection of its own.
  There is no `.debug$T` to write: no `.cv_*` directive makes a type record,
  so llvm-mc writes a type stream only for one a compiler hands it. Also
  unwind data for ARM64, whose `.seh_*` directives are a different set from
  x86-64's and whose records are a packed word where one will do and an
  extended one with epilogue scopes where it will not. All of those are
  refused with the reason. i386's `.safeseh` is refused for a reason of its
  own: GNU as, the reference for x86 PE objects here, has no such directive,
  so there is nothing to check an implementation of it against
- in Mach-O objects: armv7, whose relocations are a 32-bit object's with a
  set of its own above them (`ARM_RELOC_HALF` and its relatives) and whose
  symbols carry a mark saying which instruction set they are in; and a
  deployment version for a Darwin platform other than macOS, which llvm-mc
  reads from a triple such as `arm64-apple-ios17` and writes an
  `LC_BUILD_VERSION` for

## ISA extensions and debugging

- x86: of APX, the parts whose base instruction is itself missing — the
  user-mode MSR accesses (`urdmsr`, `uwrmsr`), the map-7 register forms of
  `rdmsr` and `wrmsrns`, AMX-TRANSPOSE's `t2rpntlvwz*` and AMX-MOVRS's
  `tileloaddrs*`, and VMX's `invept`/`invvpid`; the Xeon Phi 4FMAPS and
  4VNNIW register-group instructions, the
  `{disp8}`/`{disp32}`/`{load}`/`{store}`/`{nooptimize}` pseudo-prefixes,
  SGX, VMX, SVM, MPX and VIA PadLock
- DWARF: 64-bit DWARF, compressed debug sections, the `.cfi_*` directives
  beyond the common set (`.cfi_label`, `.cfi_val_encoded_addr`,
  `.cfi_inline_lsda`, `.cfi_fde_data` and llvm-mc's `.cfi_llvm_*`), and
  `.debug_macro`/`.debug_names`
- ARM: the divided Thumb syntax GNU as reads without `.syntax unified`
  (rsasm reads Thumb as unified syntax either way), which also means
  `.syntax divided` is accepted and ignored rather than changing how an
  operand is read, and that `-mimplicit-it=never` and `=thumb` warn about a
  conditional ARM instruction where GNU as would not have in divided source
- ARM vectors: the floating-point immediate of `vmov.f32 s0, #1.0` and
  `vmov.f64 d0, #0.5`, which needs a literal this assembler's GAS-dialect
  lexer does not read (`vcmp.f32 s0, 0` against the integer zero works);
  half-precision arithmetic (the conversions `vcvt.f16.f32`, `vcvtb` and
  `vcvtt` are there); and everything past ARMv7 and VFPv4 -- the ARMv8-A
  additions (`vrint`, `vcvta`/`vcvtn`/`vcvtp`/`vcvtm`, `vmaxnm`, `vsel`, the
  cryptographic and CRC instructions), ARMv8-M's security extension,
  ARMv8.1-M's low-overhead loops and MVE, the custom datapath extension and
  PACBTI, and the M-profile special registers of `vmrs`/`vmsr`
- AArch64: SME beyond `smstart`, `smstop` and `zero {za}` — the ZA array and
  its tiles, `zt0`, the multi-vector and strided register lists, predicates as
  counters and `psel`. That operand grammar is unlike anything else in the
  backend, and the few SVE2.2 and SVE2.3 forms written with a piece of it wait
  on it: `pext`, which indexes a predicate-as-counter, and the multi-vector
  `aesemc` and `aesdimc`, which name two register lists in one instruction.
  Beside it, three groups whose operand names belong in the generated system
  tables rather than written out by hand: FEAT_D128's `mrrs`, `msrr`, `sysp`
  and `tlbip`, which name a register pair and a 128-bit system register;
  `brb`'s two operations (BRBE); and GICv5's `gic`, `gicr` and `gsb`, whose
  operation names come from binutils' own tables as every other system
  instruction's do. `dfb` is GNU as's too, but only under `-march=armv8-r`,
  which nothing here targets.
  `movprfx` is assembled but its sequence is not checked, where llvm-mc
  refuses an instruction that does not use the prefixed register and GNU as
  warns
- PowerPC: POWER10's matrix-multiply accelerator (`xvi8ger4` and the other
  MMA instructions), POWER11's `xxaes*` and `xxgfmul128*`, decimal floating
  point, the quadword `lqarx`, `stqcx.`, `plq` and `pstq`, the `bctar`
  branches, and the privileged, hypervisor, cache-hint and synchronisation
  instructions POWER8–10 added (`stop`, `slbieg`, `hashst`, `mfdscr` and the
  like); the spellings only
  GNU as reads, so that nothing could check them (`@plt@ha`, `@sectoff`,
  `@sdarel`, `@got@dtprel@pcrel`, a halfword thread-local modifier on a
  prefixed instruction, and the thread-local modifiers in an eight-byte word
  in 32-bit code); and `@notoc`, which is a different relocation to each of
  the two references, and with it the POWER10 call
  `bl __tls_get_addr@notoc(sym@tlsgd)`
- MSP430: the large memory model (`-ml`), the interrupt-state `NOP`
  warnings and insertion, the silicon errata options, assembly-time
  relaxation (`-mQ`), and `.profiler`, `.refsym` and `.cpu`

## RISC-V, TLS and MIPS

- RISC-V: `.attribute arch` writes
  the ISA string as the source gave it, where GNU as reads it and writes back what it
  makes of it, so a string that leaves an implied extension out is not
  expanded, and neither it nor `.option arch` changes which instructions are
  accepted. `-mno-relax` has no counterpart on the command line, there being
  no per-target options there; `.option norelax` says the same thing for the
  statements it covers
- thread-local storage on the other targets: the symbols and sections are
  right everywhere, and every target with a thread-local model reads the
  access-model operands. SPARC's data operators — `%r_disp32()`, `%r_plt32()`
  and the thread-local `%r_tls_dtpoff32()`/`%r_tls_dtpoff64()`, which GNU as
  reads in `.word` and `.xword` — are not there either; llvm-mc, which is what the
  SPARC harnesses compare against, has none of them. ELF's access models are
  ELF's own, so an AArch64 thread-local operator in a Mach-O or PE object is
  refused as llvm-mc refuses it; Mach-O has a descriptor for each variable
  instead (see [Mach-O objects](macho.md)), and PE/COFF's own idea of
  the same thing is not there
- MIPS: the `.gnu.attributes` recording the floating-point ABI that GNU as
  writes and llvm-mc, the reference here, does not; the `.module` options
  that would change which instructions are accepted (the ISA names, the
  application-specific extensions), where the ones that only describe the
  floating-point unit are there; and the n32 ABI, since no target name
  selects it — `mips` and `mipsel` are o32, `mips64` and `mips64el` n64 —
  so of the two shapes of `$gp` prologue each is checked in one ABI rather
  than two. The position-independent operators are there, but not what
  `.abicalls` does to the *macros*: GNU as then reaches a symbol through the
  GOT for `la`, `j` and `jal`, in a sequence that differs by ABI, by whether
  the symbol is local and by whether a `.cprestore` has been seen, and `j`
  of a symbol stops being a jump at all, so rsasm refuses those three in
  position-independent code rather than assemble the direct form GNU ld will
  not put in a shared object. `-KPIC` has no rsasm spelling either, so
  `.abicalls` or `.option pic2` is the only way to ask for
  position-independent code. Five spellings GNU as takes are refused with
  the reason: `%neg` written as the outermost operator, which GNU as stops
  on with an internal error; a number under a composite operator, which it
  relocates against nothing; `%half` of a number, for which it writes the
  value in place of the instruction; `.gpdword` in an o32 object, where it
  writes two relocation entries for the one field and no linker reads them;
  and an addend wider than a signed 16-bit field on a `%got` of a local
  symbol, which GNU as puts in the field as a high half and refuses for a
  global symbol. `.tpreldword` is refused for the same kind of reason: GNU
  as 2.47 stops with an internal error on it, so no reference says what its
  eight bytes hold

## Arm architecture selection

- ARM: a second `.arch_extension`, or one beside an `.fpu`, takes each build
  attribute's largest value rather than merging feature bits as GNU as does;
  one on its own is exactly what GNU as writes, and
  `tools/tables/arm-attrs.py` checks every such pair. `-mfpu=` leaves the
  attributes `.fpu` would, where GNU as's option merges the unit into the
  CPU's own and so can keep a tag the directive replaces. Which instructions
  the selection has is a separate model and does merge the bits, so the two
  can disagree about a tag without disagreeing about an instruction
- ARM's floating-point unit: naming an architecture or a CPU does not take
  the unit away, because the default selection here has `neon-vfpv4` and
  nothing but a unit's own name replaces it. GNU as starts an
  `arm-none-eabi` target with no floating point, so where it refuses a
  `vadd.f32` under `-mcpu=arm7tdmi` until an `.fpu` or `-mfpu=` names a
  unit, rsasm assembles it. A unit that means none, `softfpa` or `softvfp`,
  takes it away in both
- ARM's M profile: `.arch armv7-m`, `armv6-m` and the ARMv8-M names select
  the feature set GNU as gives them, and a core with no ARM state starts in
  Thumb as GNU as's `-mcpu` does, but the instructions this backend has are
  an A-profile core's. What it accepts under an M-profile name is therefore
  wider than GNU as: the M-profile system registers (`ipsr`, `msp`), the
  narrower immediates and the width rules of the M-profile encodings are not
  modelled. `tools/tables/arm.py` says which architectures the instruction
  table claims
- ARM before Thumb-2: a 32-bit Thumb encoding is refused with the
  architecture that would take it named, where GNU as instead asks its
  encoder for a 16-bit one and refuses only what comes back wide anyway
  ("cannot honor width suffix"). The two differ over the few statements GNU
  as can rewrite to reach a narrow form, `adds r6, -1` becoming `subs r6, #1`
  on an ARMv4T, which rsasm refuses; `subs r6, 1` assembles. ARMv8-M
  Baseline's own rule, that a `mov` may take its 32-bit encoding although the
  architecture has no Thumb-2, is not modelled either, so a wide `mov` under
  `armv8-m.base` is refused where GNU as takes it
- AArch64: a mnemonic `insn.rs` encodes by hand carries the bits every row of
  its name needs, which is all a name alone can say, so one whose rows belong
  to different extensions -- `zero {za}`, which SME, SME2 and SME2.1 each
  have a form of -- is not gated at all; the forms of the generated table
  carry a set apiece and are. GNU as does not gate the `mrs`/`msr` register
  names or the PSTATE fields: its tables say which extension each belongs to
  and nothing ever turns that check on, so neither does rsasm

## 8-bit targets, m68k and AVR

- The [flat-image targets](classic.md) require locally resolved symbols.
  μnSP uses mnemonic syntax and covers ISA 1.0 and 1.1. PDP-11 includes
  EIS and FIS but lacks the later FP11 extension.
- The [Motorola 8-bit targets](motorola.md) omit vasm's `DIRECT` declaration
  and optional optimizer switches. Short branches crossing the 64 KiB wrap
  can be diagnosed as out of range. HC12 uses the original CPU12 move rules.
- [6502 variants](retro-variants.md) lack ca65's cheap local
  (`@loop`) and unnamed (`:`, `:-`) labels, `.proc`/`.scope`, `.struct`, and
  the `ZEROPAGE` segment's zero-page addressing for labels defined in it
- 8080: Intel's word operators (`AND`, `SHR`, `HIGH`, `MOD`), which AS does
  not read either
- 8051: the 8052's timer 2 names and the extended parts (80C320, 80C390,
  80251 and the rest); address spaces for `DATA`, `BIT`, `CODE` and the other
  defining words, which define plain values; and ASM51's controls
  (`$MOD51`, `$NOMOD51`), segments and relocatable output
- [Apollo 68080](classic-variants.md#apollo-ac68080) has selected AMMX, banked
  register and floating-point forms. Check the guide for the current subset.
- The m68k backend lacks the suppressed registers `zpc`,
  `za0`-`za7` and `zd0`-`zd7`, and FPU coprocessor numbers other than 1
  (`.fopt id=`); vasm's `MACHINE`, `FPU` and `CHIP` directives (use `.arch`);
  vasm's sized `fbcc.w`, which GNU as does not take either (`fbcc` is 16
  bits, `fbcc.l` 32). rsasm rejects a size on an operand whose width the
  instruction itself settles
  (`move.l #x:w,%d0`, `bra x:b`), one written in front of a suffix rather
  than after it (`x:w@GOT`, where `x@GOT:w` is the ordinary spelling), and
  one wider than the field the CPU has, which on a 68000 is a `:w` or `:l`
  displacement beside an index register. On ColdFire, an
  instruction as written that the core dropped is refused where GNU as
  substitutes one it kept (`addil #5,%a0@`, which GNU as writes as `addql`),
  since rsasm substitutes nothing
- In the Z80 GNU dialect, use `.byte`, `.word` and `.space`. The 8-bit dialect
  also accepts `db`, `dw` and `ds`.

- AVR: the `__gcc_isr` pseudo-instruction (`-mgcc-isr`), and Atmel's own
  AVRASM2 syntax, for which there is no free assembler to check against;
  `.arch` selects exactly the named core, where GNU as adds its instructions
  to those of an earlier one of the same machine

## Unwind data and linking

- The [Arm ELF writer](elf.md#arm-exception-handling) supports compact
  unwinding and `.cantunwind`. Custom personalities, handler data and
  language-specific exception descriptors are outside this subset.
- The built-in linker supports x86-64 and AArch64 ELF and PE32+.
  See [linking](linking.md) for APX and TLS limitations.

If rsasm accepts an instruction but emits a different operation, please
[report the source, target and expected semantics](https://github.com/KarpelesLab/rsasm/issues).
An ISA or ABI citation is especially useful when other tools disagree.
