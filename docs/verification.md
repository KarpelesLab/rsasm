# Verification

[Documentation](README.md) · [Project overview](../README.md)

## How to establish correctness

Start with the instruction manual for the selected ISA and operating mode.
Use the applicable ABI for object layout, relocation formulas, overflow
checks and linker transformations. The dialect manual defines how to read
the source. Tools help expose disagreements, including mistakes in the
tools themselves.

1. Write down the operation and its operands. Decode the emitted register
   fields, displacement and operand widths independently. Check the limits
   on each field and the reserved combinations.
2. For a symbolic operand, inspect the relocation type, target, offset and
   addend. Link at a known address and check the resulting operation again.
3. Check the metadata a consumer will read. For example, follow a Mach-O
   section's `reserved1` into the indirect symbol table and resolve the
   actual names at its pointer positions.
4. Compare with other assemblers. When results differ, identify the rule
   that applies, check whether both encodings are legal, and add a
   regression that states the expected semantics. Record permitted
   differences with the test. A byte match alone cannot prove correctness.

For example, a correct APX `movq` can have the right object bytes and a
relocation that causes a linker to change its destination register.
[The APX tests](../tests/x86_apx.rs) check the relocation fields and
[the link tests](../tests/link.rs) decode the resulting references.
[The SIMD tests](../tests/x86_simd.rs) check the REX2 and ModR/M fields
across register combinations. [Arm EHABI tests](../tests/arm_ehabi.rs)
check code-section links and the program that restores a frame.

## Primary specifications

| Question | Source |
|---|---|
| Which registers and memory operands do MOVQ and LOCK permit? | [Intel SDM, volume 2](https://cdrdv2-public.intel.com/843829/325383-sdm-vol-2abcd-dec-24.pdf), MOVD/MOVQ, LOCK and section 2.2.1 |
| How do REX2 and extended EVEX encode register numbers? | [Intel APX specification](https://cdrdv2-public.intel.com/861610/355828-007-intel-apx-spec.pdf), section 3.1.2 |
| Which GOT and TLS relocations describe APX operands? | [AMD64 psABI](https://gitlab.com/x86-psABIs/x86-64-ABI/-/jobs/artifacts/master/raw/x86-64-ABI/abi.pdf?job=build), section 4.4.1 |
| Which Arm register overlaps are constrained unpredictable? | [Arm A64 instruction set](https://developer.arm.com/documentation/ddi0602/latest/), shared decode for the relevant load or store |
| How does the linker identify exception tables and unwind functions? | [AAELF32](https://github.com/ARM-software/abi-aa/blob/main/aaelf32/aaelf32.rst) and [EHABI32](https://github.com/ARM-software/abi-aa/blob/main/ehabi32/ehabi32.rst) |
| What owns a grouped ELF section? | [ELF gABI section groups](https://gabi.xinuos.com/elf/03-sheader.html#section-groups) |
| What do the section attributes and indices mean? | [PE/COFF](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#section-flags), [LLVM address significance](https://llvm.org/docs/Extensions.html#sht-llvm-addrsig-section-address-significance-table) and [Apple Mach-O definitions](https://github.com/apple-oss-distributions/cctools/blob/main/include/mach-o/loader.h#L959-L970) |
| What syntax does the dialect define? | [GNU as](https://sourceware.org/binutils/docs/as/) and [NASM](https://www.nasm.us/doc/nasm03.html) |

## Building and testing

```console
$ cargo build --release
$ cargo test
$ tools/gas-diff/run.sh     # needs binutils
$ tools/mc-diff/run.sh      # needs llvm-mc and llvm-objcopy
$ tools/link-diff/run.sh    # needs cross binutils with ld
$ tools/flat-diff/run.sh    # needs cross binutils with ld, and llvm-mc
$ tools/xas-diff/run.sh     # needs tools/oracles/build.sh
$ tools/vobj-check/run.sh   # needs tools/oracles/build.sh vlink vasm-6502
$ tools/vasm-check/run.sh   # needs tools/oracles/build.sh vasm-all
$ tools/nasm-diff/run.sh    # needs NASM from tools/oracles/build.sh
$ tools/multiarch-diff/run.sh  # needs all of the above
$ tools/dwarf-diff/run.sh   # needs llvm-mc and tools/oracles/build.sh
$ tools/coff-diff/run.sh    # needs llvm-mc and tools/oracles/build.sh
$ tools/macho-diff/run.sh   # needs llvm-mc, llvm-readobj and llvm-objdump
```

The [vasm comparisons](../tools/vasm-check) assemble complete programs
for the classic CPU profiles and compare non-empty binary images. The
[Rust tests](../tests/classic.rs) check instruction fields independently,
including places where vasm and the manual disagree.

For cross tools, see [the build script](../tools/oracles/build.sh).
The CI workflow cancels superseded runs for the same branch or pull
request. Scheduled fuzzing runs independently.

## Static Linux releases

CI and the release workflow use the [same fullrust build](../.github/actions/fullrust/action.yml)
for x86-64 and AArch64. Keep the action revision and its toolchain image
digest in sync when upgrading. Both builds include all default features.

Before packaging, each CLI assembles and links [hello.s](../examples/hello.s)
for x86-64. The AArch64 CLI runs under QEMU. The runner executes the resulting
program directly to check its permissions and output. CI also checks the
CLI's ELF machine type and rejects an interpreter, a dynamic segment or
any shared library dependency.

To inspect a downloaded Linux archive, extract it and run
`readelf -Whld bin/rsasm`. Check the machine type, the absence of
`INTERP` and `DYNAMIC` program headers and the absence of `NEEDED` entries.
The static build applies to rsasm itself. Programs linked with `--link`
can still use shared libraries.

## Differential suites

The counts below describe reference runs of the corpora. The scripts
print current totals and report mismatches at the end of each run.

Where a harness compares whole objects, it compares every section a
reference writes of its own accord along with the ones the source asked for:
the build attributes (`.ARM.attributes`, `.riscv.attributes`,
`.MSP430.attributes`, `.gnu.attributes`), MIPS's `.reginfo`,
`.MIPS.options` and `.MIPS.abiflags`, V850's `.note.renesas`, AVR's
`.avr.prop` — and the header's `e_flags`. Those sections say what a linker
and a loader may do with the object, and leaving them out of the comparison
is what hid them from rsasm for as long as it did.

- `tools/gas-diff/run.sh` against GNU as 2.47, for x86 in 64-, 32- and
  16-bit mode, in AT&T and Intel syntax. 12,552 of 12,552 match.
- `tools/mc-diff/run.sh` against llvm-mc 22, for x86 and the targets LLVM
  supports. 45,970 of 45,970 match across twenty-three target variants. For RISC-V
  it also compares whole objects, relocations included, since `la` and its
  relatives are only right if the linker is told the right things; llvm-mc runs
  with `+relax` there, because relaxation is on in rsasm as it is in GNU as,
  and the `R_RISCV_RELAX` marks are left out of the comparison because llvm-mc
  puts them beside relocations GNU as does not (the corpus heads say which).
- `tools/xas-diff/run.sh` against cross GNU as 2.47 for m68k (for each CPU
  model, with corpora generated from GNU's own opcode table so that every
  form in it is assembled), SuperH, RX, RL78,
  V850/RH850, AVR, MSP430 and the Z80, vasm for Motorola syntax and for the Z80 and the
  6502, cc65's ca65 for the 6502, AS for the 8080 and the 78K0, and AS and
  SDCC's sdas8051
  for the 8051 (its Intel HEX against AS's `p2hex`), plus CC-RL, CC-RH and
  CC-RX source paired with its GNU-syntax equivalent. For ARM and Thumb it
  compares whole objects, local and mapping symbols included, against GNU as,
  the reference for literal pools and interworking, and for AArch64's literal
  pools and system instructions; for PowerPC's vector and
  POWER8–10 instructions it is GNU as's second opinion, and the check on the
  forms only GNU as accepts. `tools/oracles/build.sh` builds the references
  from checksum-pinned sources. 25,719 of 25,719 match across fifty-seven
  variants.
- `tools/flat-diff/run.sh` against a link, for flat binaries: the reference
  assembler's object, linked by GNU ld 2.47 at the same base address with the
  sections laid end to end, against `rsasm -f bin`. That is what checks the
  arithmetic a linker would otherwise do — `adrp` pages, `@ha`, `%pcrel_lo`,
  distances between sections. 205 of 205 match across thirty-one variants.
  `tools/oracles/build.sh` builds the linkers alongside the assemblers.
- `tools/link-diff/run.sh` against a link of a *whole program*: two or three
  objects that reference each other, assembled by the reference assembler and
  by rsasm, each set linked by the same GNU ld 2.47 with the same script, and
  the linked images and symbol tables compared. Bytes alone cannot show a
  relocation that names the wrong symbol or carries the wrong addend — the
  field it covers is zero in both objects — and flat-diff only ever links one
  object, so nothing else here depends on a symbol being resolved across a
  file boundary. Per target the programs cover calls and branches between
  objects, absolute and PC-relative data references with addends, the halves
  of an address (`@ha`/`@l`, `%hi`/`%lo`, `:lo12:`, `:abs_g1_nc:`,
  `:lower16:`, `hi()`/`lo()`), literal pools and constant pools loading
  another object's symbols, ARM/Thumb interworking, the GOT and PLT operands
  where the backend has them (`@GOTPCREL`, `@GOT`, `@PLT`, m68k's `@GOTPC`
  and `@PLTPC`, ARM's `sym(GOT)`),
  the x86, AArch64, PowerPC, RISC-V and SPARC thread-local access models,
  which the linker turns into local exec, ARM's and Thumb's, whose descriptor
  calls it turns into initial exec, all five MIPS models and its
  position-independent operators (`%got`, `%call16`, `%gp_rel` and the
  `%got_hi`/`%got_lo` pair, which measure from the `_gp` the script defines
  for them), weak definitions a second object overrides, `.comm`
  symbols merged between objects with different sizes, `.bss`, and
  references into another object's sections. The targets whose linker
  relaxes — SuperH, RX, RL78, MSP430, V850/RH850, AVR and RISC-V — are linked
  a second time with `--relax`, which is what their difference records,
  `R_MSP430_SYM_DIFF` pairs, `.avr.prop` and RISC-V's `R_RISCV_RELAX` and
  `R_RISCV_ALIGN` exist for: the relaxed image has to come out the same from
  both assemblers' objects, alignment and all. Two more rows link
  [PE/COFF](coff.md) objects into an image with GNU ld for mingw, where what
  a link has to get right is `@IMGREL`, `.secrel32` and `.secidx` and the
  addend a COFF relocation keeps in its field. 298 of 298 match across
  twenty-nine variants.
- `tools/nasm-diff/run.sh` against NASM 2.16.03, for the `nasm` dialect: whole
  programs compared as flat binaries, as ELF objects, relocations and global
  symbols included, and as `win64` and `win32` COFF objects.
  `tools/oracles/build.sh` builds NASM from a checksum-pinned source.
- `tools/multiarch-diff/run.sh` for files that switch targets with `.arch`,
  against the same references, one part at a time.
- `tools/dwarf-diff/run.sh` for [debug information](debug.md),
  against GNU as 2.47 or llvm-mc 22, whichever the target follows: the line
  table, frame and compilation unit sections byte for byte with their
  relocations, from hand-written snippets, `-g` and whole files from GCC and
  Clang. Three of the variants are the same targets as PE objects, against
  the mingw assembler for x86 and llvm-mc for ARM64, compared as the
  debugging sections' characteristics and bytes and every relocation with
  the addend its field holds; the Mach-O side is in `tools/macho-diff`,
  where llvm-mc is the reference for the whole object. 1,425 of 1,425 match
  across twenty-nine target variants.
- `tools/coff-diff/run.sh` for [PE/COFF objects](coff.md), against llvm-mc 22
  for x86-64, i386 and ARM64 as whole objects — every section's
  characteristics and bytes, every symbol with its auxiliary records, every
  relocation — from single statements, hand-written programs and Clang's
  output, and against GNU as 2.47 for mingw as relocations with the addends
  their fields hold. 348 of 348 comparisons match. `tools/oracles/build.sh`
  builds GNU as for mingw alongside the other cross assemblers.
- `tools/macho-diff/run.sh` for [Mach-O objects](macho.md), against
  llvm-mc 22 for x86-64, i386 and arm64: header, load commands, sections,
  symbols and relocations as `llvm-readobj` reads them, over its own corpora
  and those of `tools/mc-diff`. Some objects differ in symbol order.
  The [Mach-O tests](../tests/macho.rs) also follow each section's
  indirect symbol indices through the serialized object.

## Fuzzing and table generation

For x86, `tools/fuzz/x86.py` generates random
instructions, in all three modes and both syntaxes, some of them deliberately
invalid, and compares rsasm's bytes, relocations and accept/reject decision
with GNU as's and llvm-mc's. The general-purpose forms are written from the
Intel manual; the SIMD and newer extensions are read from GNU's expanded
opcode table, every row of them, with writemasks, broadcasts, rounding and
displacements at every disp8\*N scale. The x86 SIMD tables were derived from
that same table (`tools/fuzz/gnutbl.py` decodes it). Check any disagreement
against the Intel manuals, including cases in which both tools accept an
invalid operand or truncate a displacement.

The m68k backend is fuzzed the same way:
`tools/fuzz/m68k.py` draws instructions from GNU's own opcode table, read out
of the binutils source, for each CPU model in GNU and Motorola syntax against
GNU as, and in Motorola syntax against vasm; runs of 400,000 and 100,000
instructions find nothing. The table rsasm encodes those forms from,
`src/arch/m68k/table.rs`, is written from the same source by
`tools/tables/m68k.py`. `tools/fuzz/msp430.py` does the same against GNU as
alone for the MSP430's 430, 430X and 430Xv2 instruction sets, and 200,000
cases find no difference but the deviations the backend documents. The 8051
is fuzzed with whole programs:
`tools/fuzz/mcs51.py` assembles them with AS and sdas8051 too, and 80,000
programs find no case where rsasm differs from the references outside the
places the [coverage notes](architectures.md) describe. AVR is too: `tools/fuzz/avr.py` generates
programs from every row of GNU as's opcode table — labels in several
sections, branches near and out of reach, modifiers, data and alignment — on
twenty-one cores, compares whole objects with `avr-elf-as`'s and, for a
program with nothing undefined, the image `avr-elf-ld` links from it with
`rsasm -f bin`; 120,000 programs, 37,000 of them linked, find no case where
rsasm differs outside the deviations the [coverage notes](architectures.md) list.

Every other backend is fuzzed too, and all of them from one place. RISC-V
draws its forms from the operand format strings in binutils' `riscv-opc.c`
and goes to llvm-mc and `riscv64-elf-as`; MIPS, SPARC, SuperH, RX, RL78,
V850/RH850 and the Z80 take their cases from the *other* side of binutils —
GNU objdump's disassembly of random bytes, which reaches every operand value
a form allows and shares nothing with either assembler's parser — and go to
whichever references that target has. The 6502, the 8080 and the 78K0 are
fuzzed with whole programs against ca65 and the Macro Assembler AS, as the
8051 already was, and `nasm` source against NASM itself.
`tools/fuzz/run.sh` runs all twenty-one with one seed and bounded counts —
768,000 cases in a little over two
minutes on a four-core runner — which is what CI runs on every pull
request; the nightly run uses the date as its seed and ten times the cases.
A fuzzer that compared nothing fails the job as loudly as one that found a
difference. See [the fuzzing guide](../tools/fuzz/README.md).

AArch64's SIMD, floating-point and SVE table is derived from llvm-mc rather
than written: `tools/tables/aarch64.py` disassembles random instruction words
to find every form llvm-mc prints, measures where each operand's bits go by
assembling the form with one operand changed at a time, and checks every form
against llvm-mc before writing `src/arch/aarch64/table_data.rs` (6,794 forms) and
the corpora that check it, `tools/mc-diff/aarch64-{simd,sve,gp}-words.txt`
(20,329 lines, compared a batch at a time). The general-purpose groups that
are families of the same shape go through it too, and are the `gp` corpus:
the load/store exclusives and the acquire/release accesses, the LSE, LSE128,
LSUI, RCPC and FEAT_THE atomics, FEAT_LSCP's acquire-release pair, the
pointer-authentication instructions that
name a register (the `paciasp`-style hints, which both references treat as
mnemonics of their own, stay in `insn.rs`), memory tagging, the CRC32
checksums, and the unprivileged `ldtr`/`sttr` and byte and halfword
`ldapurb`/`stlurb` unscaled accesses — one form per access size and
signedness over a 9-bit signed offset, which is the shape a row holds.
FEAT_LSFE's floating-point atomics come in with the `simd` corpus instead,
since `ldfadd s0, s1, [x2]` names floating-point registers.
A general-purpose instruction that is *one* form rather than a family goes to
`insn.rs` instead, because each of those constrains an operand in a way a
measured row has no way to say: `bfc` computes its rotation from its field
width and bounds their sum, `ld64b` and `st64b` name the first of eight
consecutive registers so only an even one up to `x22` will do, `rprfm` reads
an operation name or a six-bit number scattered over the word, `udf` has no
opcode bits at all, and `rmif`, `setf8`, `cfinv`, `ctz`, `wfet`, `maddpt` and
`bc.<cond>` each join a family `insn.rs` already writes out. Two families are
there for the same reason: FEAT_MOPS's 132 memory copies and sets, whose three
registers must all be different and whose operands are an address and a
register written back with nothing for the `!` to apply to, and FEAT_CMPBR's
thirty compare-and-branches, whose target is a fixup no row can hold.
`tools/tables/aarch64.py check` says whether the table is still what llvm-mc
gives. The backend is fuzzed by `tools/fuzz/aarch64.py`, whose cases are
llvm-mc's or GNU objdump's disassembly of random words, a quarter of them
mutated into likely-invalid ones. Several classes need a separate check.

- Verify immediate widths. LLVM 22 can truncate the offsets in
  `ext v0.8b, v1.8b, v2.8b, #8` and `scvtf s0, w0, #33`. rsasm rejects
  these values.
- Check the shared decode constraints in the Arm manual. Both GNU as
  and LLVM 22 can emit `ldxp x0, x0, [x0]`. Identical destinations trigger
  `Unpredictable_LDPOVERLAP`. rsasm diagnoses the overlap, and the fuzzer
  checks the register numbers independently. The same policy covers
  writeback to a data register and a store-exclusive status register
  overlapping a source. See [the negative tests](../tests/aarch64.rs).
- Separate spelling differences from encoding constraints. For example,
  `ld64b x0, [x1, #0]` spells out the zero offset that LLVM 22 requires
  the source to omit.

`smstart`, `smstop` and `zero {za}` are handwritten.

The system instructions are generated the same way from the other reference:
`tools/tables/aarch64-sys.py` takes the names from binutils' own tables —
`opcodes/aarch64-sys-regs.def` and the `aarch64_sys_regs_*` arrays — and
every encoding from a run of `aarch64-elf-as`, writing
`src/arch/aarch64/sysreg_data.rs` (1,619 `mrs`/`msr` registers with what each
allows, 12 PSTATE fields, 284 `dc`/`ic`/`at`/`tlbi` operand names and 73
aliases of `hint`) and a line per name to whichever corpus can check it:
`tools/mc-diff/aarch64-sys-words.txt` where llvm-mc gives the same word, and
`tools/xas-diff/aarch64.txt` where it does not know the name at all, which is
most of the newer ones. `msr` of a register the architecture says is
read-only warns, as GNU as warns; neither assembler refuses it.

Literal pools are GNU as's feature, so GNU as is the reference for them:
`tools/xas-diff/aarch64-relocs.txt` compares whole objects, mapping symbols
and relocations included, and `tools/flat-diff/aarch64-gas.txt` compares
linked images. Unlike its own ARM port, and unlike llvm-mc — which turns
`ldr x0, =1` into `mov x0, #1` and writes its entries in the order they were
used — GNU as on AArch64 always loads from the pool, groups the entries by
width, aligns each run and shares an entry between loads of the same value:
rsasm does what GNU as does.

PowerPC's AltiVec, VSX and POWER8–10 instructions are fuzzed the same way by
`tools/fuzz/powerpc.py`, which draws its forms from the operand kinds in GNU
binutils' opcode table and runs all three PowerPC targets. A run of 600,000
instructions finds no case where rsasm differs from both references other
than the two refusals it makes on purpose: a doubleword instruction in 32-bit
code, and a register name from another bank (`%vs3` where a general-purpose
register goes), which both read as its number. The instruction table behind
them, `src/arch/powerpc/vector.rs`, is written from that same opcode table by
`tools/tables/powerpc.py`, never by hand.

ARM and Thumb are derived and fuzzed the same way. `tools/tables/arm.py`
reads the five tables in binutils' `opcodes/arm-dis.c` — the A32, 16-bit
Thumb, 32-bit Thumb, coprocessor and NEON ones — and turns each row's format
string, which spells out where the disassembler finds every operand, into
the form an assembler encodes from, writing `src/arch/arm/table.rs` (2,523
forms under 712 spellings). Every row is accounted for: it becomes a form,
its mnemonic belongs to a hand-written encoder (the ones whose bytes depend
on more than the operands — the data-processing group with its Thumb width
selection, the branches, the literal pool, `ldm`/`stm`, `it`, `cbz`,
`msr`/`mrs`), it is a spelling only the disassembler prints, or its
architecture is out of scope; a row that is none of those is an error, and
`tools/tables/arm.py check` says whether the file is still what binutils
gives. Where the disassembler's table is looser than the instruction set —
it will print `vneg.f8`, a `vext` immediate too wide for its registers, or a
quadword register where only a double one goes — the restriction comes from
the operand kinds of gas's own `insns[]`, and what neither table says is
written out in the script with the reason. `tools/fuzz/arm.py` then
generates random instructions from those same format strings, read again and
independently, and compares rsasm against GNU as and llvm-mc in both
instruction sets; runs of 20,000 instructions find no case where rsasm
differs from both. GNU as takes a condition on `vaddl` and `vsubl`, alone of
the NEON instructions, which is the one recorded deviation.

The GAS, LLVM and cross-assembler suites also compare whole objects for every ELF target, from the
`*-relocs.txt` corpora: each allocated section's type, flags, size, alignment
and bytes, the global, weak and undefined symbols, and every relocation, read
the way a linker reads it (`tools/mc-diff/canon.sh`). Bytes alone cannot show
a reference that should have been left to the linker, or one relocated
against the wrong symbol: the field is zero either way. Those corpora walk
each binding — local, global, weak, hidden and the other visibilities, `.set`
aliases either way round, `.globl` after use, another section, undefined —
through branches, calls, PC-relative loads and data.

## Interpreting differences

Where rsasm and the reference legitimately differ, the corpus says so rather
than dropping the case. The standing example is alignment padding in
executable sections, where GNU as picks its no-op sequence by `-mtune`; only
the total length is fixed. In flat binaries it is branches between sections:
a reference assembler cannot know how far away another section will be and
takes the longest form, while rsasm, which lays the image out itself, takes
the shortest that reaches; the flat corpora write those widths out.

For ARM, individual instruction comparisons use llvm-mc. Most program
comparisons use GNU as. They check where literal pools go and what they
share, mapping symbols, which branches become `blx` and which are left to
the linker, how relaxation sizes Thumb instructions, and that a code
section's end is padded to a word. rsasm follows
GNU as there, and llvm-mc where the two only differ in spelling: Thumb
alignment padding uses 16-bit no-ops, and `adds r0, r0, #1` keeps the
three-operand form, where GNU as uses 32-bit no-ops and the 8-bit form. In
the vector instructions it is llvm-mc that is the looser of the two, and
rsasm follows GNU as: a condition, a width suffix or an immediate wider than
the element size is refused on a NEON instruction, as is a quadword register
where only a double one goes. The exception is the `al` condition, which
llvm-mc takes everywhere and GNU as refuses on anything unconditional --
except where some other form of the mnemonic is conditional, which is how it
comes to take `vnegal.f32 d0, d1`; rsasm takes it everywhere. Two things GNU
as refuses are assembled here, since llvm-mc writes for both the object rsasm
writes: an ARM branch to a local label an odd number of halfwords into Thumb
code in another section, whose offset GNU as checks before the linker has
placed the section, and a literal pool entry holding a difference of labels
its parser cannot fold (`ldr r0, =l1-l0`). See [the cross-assembler guide](../tools/xas-diff/README.md) and
the ARM backend's module documentation.

## Measuring assembly time

Build two optimized executables with the same Rust version, Cargo features
and build options. Save the first outside the target directory before
building the second. On a POSIX system with Python and `wait4`, run

```sh
tools/bench.py /tmp/rsasm-before target/release/rsasm --runs 9
```

The script alternates execution order, discards a warm-up pair, and checks
for identical, nonempty output on every run. It reports median elapsed
time, user plus system CPU time and peak resident memory per process.
Small jobs can inherit the Python parent's resident memory as a lower
bound. Use `--size 50000` for larger inputs or repeat `--case labels` and
`--case ihex` to select particular workloads. On Linux, prefix the command
with `taskset -c 3` to run both builds on the same logical CPU.
