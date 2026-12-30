# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/KarpelesLab/rsasm/compare/v0.1.3...v0.2.0) - 2026-12-30

### Other

- Implement separate Jaguar GPU and DSP encoders and check shared instruction fields
- Support W65C802 and W65C816, including width declarations and bank addressing
- Assemble Motorola 6800, 6801, 6803 and 68HC11 flat images
- Encode Trillek TR3200 register, inline and extended formats
- Select ARMv1–v4T profiles and encode early status writes, Thumb branches and interworking
- Apply ca65 CPU selectors within the 6502 family
- Assemble W65C02, C64 DTV and HuC6280 instructions in the retro backend
- Let 8-bit and Motorola backends disambiguate bare mnemonics and directives
- Assemble Apple II SWEET16 programs with register and branch checks
- Keep the opcode tables required by fuzzers in both CI caches
- Restore CI's vasm 2.0f builds from checksum-verified mirrors
- Build and verify fully static Linux releases with fullrust
- Check load-pair register fields against Arm constraints in the differential fuzzer
- Enforce APX reserved REX2 opcode rows while retaining valid alternative encodings
- Keep the README short and organize the architecture, format and verification guides under docs
- Diagnose invalid NASM TIMES counts only once branch widths settle
- Support nested NASM DUP, typed data lists and uninitialized storage reservations
- Enforce Arm load overlap constraints even when other tools encode the instruction
- Keep earlier references intact when reassigning relocatable GAS symbols
- Repeat NASM data lists and fixed instruction patterns after layout, including relocations
- Retain relocatable aliases with same-section distances in their addends
- Use fixed-size instruction slices in MOVQ field assertions
- Emit Arm EHABI unwind indices, compact programs and linked exception tables
- Verify indirect Mach-O pointers through the section and symbol tables
- Emit LLVM address-significance tables for ELF and COFF
- Verify MOVQ bit fields, LOCK forms and relocation offsets against the x86 specifications
- Check x86 displacements before narrowing and use full-width accumulator addresses
- Use prefix-preserving GOTPCREL for APX references passed to qld by --link
- Cancel superseded CI runs per branch or pull request
- Distinguish COFF sections with Clang unique IDs
- Validate ELF symbol sizes and preserve undefined alias targets
- Check AArch64 memory operand classes, writeback modes and unpredictable register overlaps
- Keep FS and GS addresses absolute under NASM default rel unless explicitly overridden
- Write ELF section groups with COMDAT signatures and associated relocations
- Preserve APX prefixes during GOT and TLS relaxation and sign-check imm32 relocations
- Resolve space sizes as constants and relocate symbolic fill bytes
- Keep flat image origins and alignment, skip unallocated sections and reject overlaps
- Retain explicit empty ELF sections, numeric types and entry sizes
- Snapshot absolute GAS assignments and protect existing symbol definitions
- Validate output class and base addresses and derive layout from the selected format
- Validate LOCK memory destinations and reject conflicting x86 prefixes
- Keep Mach-O indirect symbol entries contiguous across section switches
- Match GAS operator precedence, per-item LEB positions and fill syntax
- Encode MOVQ general registers in ModRM.r/m for XMM and MMX transfers
- Use a range pattern for m68k control register digits
- Merge 32-bit Mach-O objects and x86 compact unwind
- Recompute the counts after APX
- Merge x86 APX
- Recompute the counts after the feature models
- Merge master into the Mach-O work
- Say what the corpora check and what reads the triple
- Merge the ARM and AArch64 feature models
- Recompute the counts after the AArch64 families
- Merge branch 'master' into worktree-agent-a2dd6c291a99444e8
- Drop the fuzzer's ignored class from its own documentation
- Keep the 32-bit objects and the compact unwind words in the tests too
- Let `pushp` take `rsp`, and say what the APX table builders take
- Say which of a 32-bit relocation's fields holds the distance
- Say the Mach-O writer's arithmetic once
- Merge remote-tracking branch 'origin/master' into worktree-agent-afa999ab11054ab8e
- Check APX against both references, and stop ignoring it
- Assemble APX
- Merge remote-tracking branch 'origin/master' into worktree-agent-a2dd6c291a99444e8
- Refuse what the architecture selected does not have, on ARM and AArch64
- Merge the AArch64 copy, set, atomic and compare-branch families
- Bring the second Mach-O count up with the first
- Note the AArch64 extensions in the changelog
- Pass the Mach-O harness the same AArch64 features as the ELF one
- Move the memory-tagging system names to the corpus both references read
- Say in the README what the AArch64 backend now reads
- Write 32-bit Mach-O objects, for i386
- Write CodeView line and file information for PE/COFF objects
- Write a section index with no offset in its field
- Assemble the one and two forms of the newest extensions
- Measure FEAT_LSFE, FEAT_LSCP and the SVE2.2 and SVE2.3 additions
- Assemble FEAT_CMPBR's compare-and-branch
- Assemble FEAT_MOPS's memory copies and memory sets
- Fit each shape from a stream of its own
- Write x86-64's compact unwind table, for the macOS that reads one
- Read a pinned archive from the Internet Archive when its host is down
- Build on the Rust the crate says it needs
- Ask cargo where the binary is, rather than assuming
- Correct the Mach-O object count
- Recompute the counts after the four-way merge
- Merge the AArch64 instructions a family could not hold
- Merge the RISC-V differences a relaxing linker has to resolve
- Merge Mach-O compact unwind and the PE unwind of a COMDAT function
- Count the floating-point atomics the sweep actually found
- Leave a RISC-V difference of two labels to the linker where it can move
- Merge remote-tracking branch 'origin/master' into worktree-agent-a16bb58d63b0cd8e5
- Recompute the counts, and keep two Mach-O objects checked without llvm-mc
- Make up Thumb's `it` blocks, and read `.thumb_set` and three suffixes
- Merge remote-tracking branch 'origin/master' into worktree-agent-a84ba1cb31f972f52
- Assemble the AArch64 general-purpose forms that are one each
- Let a loaded machine cap the fuzzers it runs
- Describe an arm64 Mach-O frame in the compact unwind table, and finish the
- Associate a COMDAT function's unwind data with the code it describes
- Fuzz against the pinned assembler, and blank what a linker fills in
- Link against qld 0.1.1
- Recompute the counts after the AArch64 and RISC-V merges
- Merge RISC-V linker relaxation and the references it defers
- Merge the AArch64 atomics, pointer authentication and memory tagging
- Merge master's m68k work into the AArch64 atomics
- Merge in-process linking through qld
- Recompute the counts after the MIPS and debug-information merges
- Merge remote-tracking branch 'origin/master' into worktree-agent-abab2f3659b615329
- Write RISC-V's relaxation markers, and leave the linker what it may move
- Recompute the counts, and record what the two references settle
- Merge DWARF and call frame information in Mach-O and COFF
- Merge the MIPS position-independent operators and gp setup
- Merge remote-tracking branch 'origin/master' into worktree-agent-adfec90d1b679ca29
- Recompute the counts after the m68k merge
- Check the non-ELF debugging sections on every run
- Assemble MIPS position-independent code and the $gp prologues
- Let the fuzzer reach the AArch64 groups the table gained
- Assemble AArch64 memory tagging, which llvm-mc was never asked for
- Assemble the AArch64 pointer-authentication instructions
- Link assembled objects into a program with qld, in process
- Assemble m68k's position-independent suffixes, `:b`, and only `.long`
- Assemble the AArch64 LSE atomics, and the pairs they name
- Write DWARF and call frame information into Mach-O and PE/COFF objects
- Assemble the AArch64 load/store exclusives and acquire/release accesses
- Assemble @SIZE on x86-64, and fold the sizes this file settles
- Recompute the counts after the modifier-refusal merge
- Merge master's m68k thread-local operands into the modifier refusal
- Refuse a relocation modifier the backend does not know in an operand
- Recompute the counts after the m68k thread-local merge
- Give m68k its thread-local access models
- Merge the RISC-V thread-local operands and descriptors
- Merge master's ARM coprocessor loads into the RISC-V thread-local operands
- Merge master's AArch64 and m68k work into the RISC-V thread-local operands
- Recompute the counts after the ARM merge
- Merge master's MIPS and SPARC thread-local operators into the RISC-V ones
- Merge the ARM coprocessor loads and the encoder that can relocate them
- Recompute the counts after the SPARC, AArch64 and m68k merges
- Recompute the counts after the coprocessor-label merge
- Assemble RISC-V's thread-local operands, in RV32 and RV64
- Merge the m68k section directive and the directive sweep behind it
- Merge the AArch64 literal loads, GOT operators and folded differences
- Say that m68k drops a thread-local suffix rather than refusing it
- Merge the SPARC thread-local operators
- Merge remote-tracking branch 'origin/master' into worktree-agent-aeb1909058a371e5a
- Assemble the coprocessor transfers that name a label, and adr of a weak symbol
- Merge remote-tracking branch 'origin/master' into worktree-agent-aabb73d8121fb4cea
- Read GNU as's .section in Motorola source, and the rest of the m68k directives
- Give SPARC its thread-local access models, in V8 and V9
- Follow GNU as on AArch64 literals, GOT operators and label differences
- Give MIPS its thread-local access models
- Recompute the counts after the ARM thread-local merge
- Merge the ARM thread-local suffixes and marks
- Recompute the counts after the thread-local and common-symbol merges
- Merge master's AArch64 thread-local operators into the ARM ones
- Assemble ARM's thread-local operands, in A32 and Thumb
- Merge the common-symbol alignment and directive-only symbols
- Merge the PowerPC thread-local modifiers
- Recount the rows and harness totals after the common-block cases
- Give PowerPC its thread-local access models, in both word sizes
- Merge master into the AArch64 thread-local work
- Merge remote-tracking branch 'origin/master' into worktree-agent-a83896ae72d1683fe
- Align common blocks and write directive-only symbols as GNU as does
- Give AArch64 its thread-local access models
- Bring the Mach-O count up to the thread-local cases
- Merge ARM loads that name a label
- Recount the ARM row and the harness totals after the PC-relative loads
- Merge master into the thread-local storage work
- Merge remote-tracking branch 'origin/master' into worktree-agent-ac8c8e5ff29ea168b
- Assemble ARM loads that name a label instead of a pool entry
- Give thread-local symbols STT_TLS, and x86 its TLS access models
- Merge master into the MIPS register-mask and fuzzer-coverage work
- Count a MIPS double as the register pair it is, and fuzz what was being dropped
- Recompute the case counts and say how the table is derived
- Merge the ARM relocation suffixes and the halves of an address
- Merge the SPARC floating-point families
- Merge the AArch64 address-group operators and the pmov index
- Merge the PowerPC branch and halfword relocation modifiers
- Merge the MIPS condition flags, conditional moves and jalx
- Assemble ARM's GOT and PLT operands and the `:lower16:` halves
- The SPARC floating-point families the fuzzer was skipping
- Build an AArch64 address out of move-wide groups, and index pmov
- Give PowerPC the PLT, GOT, TOC and high-half relocation modifiers
- Merge master into the condition-flag work
- Merge the settled NASM dialect differences
- Settle the NASM differences the fuzzer had only written down
- Merge the 78K0 fuzzer and the assembler that made it possible
- Name the floating-point condition flags, and assemble jalx
- Give the 78K0 the second opinion it was said not to have
- Merge the ELF attribute sections and the directives that drive them
- Say why the not-generated list starts at 2
- Write down the flat-binary branch width NASM and rsasm disagree on
- List the pmov spelling among what AArch64's fuzzer drops
- Record the `pmov` index the AArch64 table does not have
- Say what the branch-over-a-gap cases are for, and what they found
- Say what the RISC-V program cases reach, and what they found
- Mention FUZZ_TIMEOUT in the runner's documentation
- Account for what other seeds turn up
- Refuse an attribute value of the wrong kind
- Say in the RISC-V fuzzer's docstring what the program cases are for
- Kill a fuzzer that hangs, and say which one it was
- Check for llvm-readobj before the fuzz job runs
- Describe the three whole-program fuzzers in the README
- Say how much the fuzz job runs and how long it takes
- Say which MIPS section GNU as writes differently
- Match only a section whose name ends in `.attributes`
- Merge master: one long branch candidate, the shorter of the two
- Point the MIPS ABI flags at the directive that changes them
- Put `.gnu_attribute`'s tags where GNU as puts them
- Fold an index with no base in the NASM dialect
- Take MIPS's `.module`, which is what `.MIPS.abiflags` records
- Keep the table-driven ARM attributes over the fixed blob
- Merge branch 'master' into worktree-agent-af330d8532707c28d
- Compare the ABI sections and `e_flags` in every harness
- Give CI three times the cases: 745,000 in under two minutes
- Record the `adr` expression GNU as refuses
- Account for what a heavier run turns up
- Fuzz the NASM dialect against NASM
- Narrow the RL78 truncation rule to branches
- cargo fmt
- Fuzz whole branches over a gap, not only single instructions
- List the new fuzzers in both READMEs
- Merge branch 'master' into worktree-agent-aacdb62e96c7282d5
- Fuzz the 6502 and the 8080, and expand a RISC-V branch that cannot reach
- Link a program in three objects, with local labels in another section
- Merge branch 'master' into worktree-agent-ae93b7b64c2f30ed1
- Fail the PE comparison when objdump does, not silently
- Say in the README what GNU as refuses and rsasm assembles
- Take `.gnu_attribute`, and write the section it asks for
- cargo fmt
- Write V850's `.note.renesas`
- Write `.reginfo` and `.MIPS.abiflags`, as llvm-mc does
- Run the fuzzers in CI, and say how to repeat a failure
- Note the AArch64 movz/movk modifiers among the gaps
- Say in the corpora what a difference of two symbols cannot be
- Link PE/COFF images too
- Write `.riscv.attributes`, and take `.attribute`
- Write `.ARM.attributes`, as GNU as does
- Fuzz SuperH, RX, RL78, V850 and the Z80
- Wire link-diff into CI and the README
- Link RX, RL78, MSP430, V850 and AVR programs
- Say why two things GNU as refuses are assembled here
- Link SPARC, m68k and SuperH programs, and read `#function`
- Fuzz SPARC, and read the forms its disassembler prints
- Link PowerPC and MIPS programs too
- Pad a section's tail for the instruction set its last fragment holds
- Widen a RISC-V branch that cannot reach its target
- Fuzz RISC-V and MIPS, and read the aliases both references read
- Give ARM objects the .ARM.attributes GNU ld reads
- Link whole programs, and mark the GOT loads a linker may rewrite
- Set a Thumb `adr`'s interworking bit in its addend
- Give every fuzzer one summary line and a runner to drive them from
- Refuse a wide pool entry that is not a number in the engine too
- Say what the pools hold in the README, and keep an overflow quiet
- Test the wider and narrower pool entries
- Put the pool layouts in the ARM and Thumb corpora
- Share a pool entry by what the source wrote, not by its i64
- Assemble the VFP and halfword literal loads
- Give the literal pool a per-backend layout policy
- Merge the release commit
- Reconcile the ARM pool findings with the DWARF comparison
- ARM whole-program pool fuzzer, and fixes it found

### Other

- ARM and AArch64: gate what assembles on the architecture, CPU, unit and
  extensions selected, through `.arch`, `.cpu`, `.fpu` and
  `.arch_extension` or the new `-march=`, `-mcpu=` and `-mfpu=` options, as
  GNU as does
- x86: APX -- the registers `r16`-`r31`, the REX2 prefix, the extended EVEX
  forms with a new destination register and `{nf}`, `ccmp`/`ctest` with
  `{dfv=...}`, `cfcmov`, `setzu`/`imulzu`, `push2`/`pop2`/`pushp`/`popp` and
  `jmpabs`
- ARM: make up the `it` block a conditional Thumb instruction needs, as GNU
  as's `-mimplicit-it` does, with the option spelled the same
- ARM: read `.thumb_set`, and carry a symbol's Thumb marks onto a `.set`
  alias of it
- ARM: take a difference of labels as the number an eight-byte `vldr` literal
  pool entry has to be, where GNU as's parser folds one
- ARM: read the `(SBREL)`, `(TARGET1)` and `(TARGET2)` data suffixes
- Mach-O: read the deployment target out of a Darwin target triple, and with
  it write x86-64's compact unwind table, which llvm-mc writes from macOS
  10.6 on
- Mach-O: 32-bit objects for i386, with the narrower structures, Mach-O's
  generic relocations and the scattered records a difference of symbols and a
  reference into a symbol need
- Mach-O: mark a `.set` alias of a position inside a label as not to be
  dead-stripped, as llvm-mc does
- AArch64: FEAT_MOPS's 132 memory copies and memory sets, whose stage and
  hints are spelled into the mnemonic, from `cpyfp` to `setgoptn`
- AArch64: FEAT_LSFE's 60 floating-point atomics -- `ldfadd` to `stbfminnml`
  -- in their four orderings, their three sizes and their BFloat16 flavour
- AArch64: FEAT_CMPBR's 30 compare-and-branches, each of the ten conditions
  over a whole register, its low halfword and its low byte, and against a
  six-bit number
- AArch64: FEAT_LSCP's acquire-release pair, `ldap`, `ldapp` and `stlp`
- AArch64: the SVE2.2 and SVE2.3 additions llvm-mc can encode -- `expand`,
  `firstp`, `lastp`, `addqp`, `addsubp`, `luti6`, the narrowing converts and
  the predicated forms of what was already there
- AArch64: FEAT_GCS's guarded call stack, FEAT_ITE's `trcit`, FEAT_TME's
  `tstart`, `ttest` and `tcancel`, and the thread switches of FEAT_TEV and
  FEAT_POE2

## [0.1.3](https://github.com/KarpelesLab/rsasm/compare/v0.1.2...v0.1.3) - 2026-09-21

### Other

- Merge the v0.1.2 release commit
- Assemble bic, bics, orn and eon with an immediate

## [0.1.2](https://github.com/KarpelesLab/rsasm/compare/v0.1.1...v0.1.2) - 2026-09-21

### Other

- Have the hexdump example read diagnostics through the accessors
- Cut the public API down to the surface that is actually supported
- keep the vector operand types out of the public API
- Document the ARM vector instructions and how their table is derived
- Merge master into the ARM vector work
- corpora and tests for the vector instructions
- fuzz the vector instructions, and what that turned up
- the NEON structure loads and stores
- the VFP and NEON data-processing instructions
- corpora and tests for the rest of the instruction set
- fuzz both instruction sets against GNU as and llvm-mc
- the user-mode and exception-return block transfers
- the Thumb-2 forms, ldrd/strd, the preloads, cbz and banked msr
- derive the instruction table from GNU's own
- Merge the x86 AVX-512 subsets, VEX extensions and AVX10
- Merge the 680x0 FPU, MMU and ColdFire instruction sets
- keep the new tables and CPU model out of the crate's public API
- Merge master: the Intel 8051 backend and PowerPC's vector instructions
- note the ColdFire check in generic's module docs
- the rest of the 680x0 family
- check the hand-written encoders' output against GNU's ColdFire forms
- m68k fuzzer: vasm mode with GNU as as tie-breaker; READMEs for the fuzzer and xas-diff keys
- tests for the FPU, MMU, CPU models, float formats, e_flags and relaxation
- keep FPU and MMU addresses absolute, as the integer instructions do
- e_flags as GNU as writes them, PC-relative stand-ins only within a section, .arch in multiarch-diff
- hand-written corpora for the FPU, MMU, relaxation and .arch
- corpora covering every form of GNU's table, one key per CPU model
- fuzz against GNU as; emulate far DBcc, jump to numbers, ColdFire index rules
- generate GNU's opcode table and encode the rest of the 680x0 family from it

### Changed

- The public API is now a small, documented surface: `Assembler` and the
  methods that drive it, `Options` and its `with_*` builders, `output::Format`
  and the writers' `build`, `arch::lookup` with the `Architecture` trait,
  `section::SectionId`, the diagnostics types and `lexer::Dialect`. The
  backends, the lexer internals, the expression arena, the interner, the
  parser, the macro engine, the layout and the relocation classes are no
  longer reachable, or are marked `Not API.` and hidden from the docs.
- `Options` is `#[non_exhaustive]` and its fields are private; build it with
  `Options::new()` and `with_relocatable`, `with_base_addr`,
  `with_include_path`, `with_dialect`, `with_syntax`, `with_dwarf_version`,
  `with_debug_source` and `with_format`, and read it back with the matching
  getters.
- The public enums and structs that will keep growing are `#[non_exhaustive]`,
  so matching on `Format`, `Dialect`, `SectionKind`, `Severity` and the rest
  needs a wildcard arm outside the crate.

## [0.1.1](https://github.com/KarpelesLab/rsasm/compare/v0.1.0...v0.1.1) - 2026-09-14

### Other

- Tidy the 8051 backend, and cache AS's headers in CI
- Add Intel HEX output, and document and test the 8051
- Add an Intel 8051 (MCS-51) backend
- Merge master: ARM literal pools and mapping symbols, x86 32- and 16-bit coverage
- Describe the assembly source with -g, and check the compilation units
- Merge master: per-fragment backends, NASM, symbol preemption, section alignment
- Write GNU as's version 2 line tables with its opcode base of 10
- Share CIEs as GNU as 2.47 does, and place RX rows where its port does
- Check DWARF from GCC and Clang output for every target Clang assembles
- Assemble GCC's debug-info output for x86: .value, dashed section names, short inc/dec
- Accept 32-bit push and pop outside long mode
- Match the references' frame alignment, CIE sharing and relocated fields
- Write .debug_line and .eh_frame/.debug_frame from .loc and .cfi_* directives
- Update the cross-assembler case count
- Merge RX label-difference immediates folded and relaxed as GNU as does
- Merge re-lexing after a mid-file .arch, with per-fragment targets
- Merge SuperH PC-relative load ranges, data alignment and in-order relaxation
- Run the flat-binary link comparison in CI
- Merge flat-binary resolution of page, split and paired fixups
- Resolve page, split and paired relocations in flat binaries
- Relax RX branches the way GNU as does, shrinking included
- Keep the macro expander on Rust 1.89, and the CC-RL include test on Windows
- Merge the CC-RL, CC-RH and CC-RX dialects
- Read Renesas CC-RX source with -d ccrx
- Read Renesas CC-RL and CC-RH source with -d ccrl and -d ccrh
- Bring the README up to date with fourteen backends and the cross harness
- Write e_flags the way each target's reference assembler does
- Put SuperH addends in the field, and give MIPS n64 RELA relocations
- Relocate sym - label as PC-relative when the label is in the field's section
- Read quoted strings the Motorola and Renesas way
- Add the m68k backend: 68000/68010/68020, Motorola and GNU syntax
- Let the cross-assembler harness share one oracle build
- Scaffold six backends and a cross-assembler differential harness
- Remove a stray a.out, and ignore it
- Add the Motorola and Renesas dialects
- Pin the llvm-mc oracle to LLVM 22, and fix the docs build
- Give i386 objects i386 relocation numbers, and keep the ELF class fixed
- Let the lexer classify malformed numbers instead of reporting them
- Add SIMD to the x86 backend: MMX through AVX-512
- Split the x86 instruction table into one module per family
- Make the test helpers architecture-generic
- Let a fixup scatter its value through an instruction word
- Add an llvm-mc differential harness and scaffold seven new backends
- Add CI, crates.io, docs.rs and license badges to the README
