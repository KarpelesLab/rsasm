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

[AAELF32 mapping symbols](https://github.com/ARM-software/abi-aa/blob/main/aaelf32/aaelf32.rst#mapping-symbols)
must cover a mixed code and data section from offset zero. With an initial
`.word` followed by `.space` and an instruction, GNU as 2.47 starts its
first `$d` at offset four. The [Arm ELF tests](../tests/arm_gas.rs) check
the initial `$d` and the instruction encoding directly. The cross-assembler
range tests use one `.space` for the same bytes so both assemblers describe
the full data range.

## Compiler-generated assembly

On x86-64 Linux, run `cargo build --release` and
[`tools/compiler-check/run.sh`](../tools/compiler-check/run.sh). GCC and
Clang invoke rsasm through `-B`. The check records each invocation, so
using an integrated assembler by accident fails the test. It links and
runs the resulting programs and checks thread-local variables, indirect
functions, C++ inline variables and section garbage collection.
A separate SSE4a check disassembles GCC and Clang output, so the
build machine need not support these AMD instructions.

Add `--native` to repeat the CI check. A separate locked Cargo project
builds `ring`, `aws-lc-sys`, bundled SQLite and Zstandard from a clean
target directory and calls each library. These are test inputs only.
Set `RSASM` to an absolute path to try another build.

Run [`tools/compiler-check/cross.sh`](../tools/compiler-check/cross.sh)
with Clang, LLD and the LLVM utilities on `PATH`. CI uses LLVM 22.
The script compiles a freestanding C file for Arm, Thumb, AArch64, RISC-V,
PowerPC, MIPS, SPARC V8 and V9, Linux i386 and x32, Windows x86 and
Darwin x86-64 and arm64. Each compile emits assembly for rsasm to read. It checks the object format, defined
and undefined symbols, a call relocation and the DWARF compilation unit.
The SPARC cases also check the GOT and PLT relocations. LLD performs a
relocatable link for every ELF target it supports here, which excludes
32-bit SPARC. For i386 and x32, a final link also resolves TLS references.
The script verifies DWARF after that link because LLVM 22 can crash while
reading unresolved x32 debug relocations. The targets need no sysroots
or emulators. This checks object interoperability and leaves
execution to the native test.

## Primary specifications

| Question | Source |
|---|---|
| Which registers and memory operands do MOVQ and LOCK permit? | [Intel SDM, volume 2](https://cdrdv2-public.intel.com/843829/325383-sdm-vol-2abcd-dec-24.pdf), MOVD/MOVQ, LOCK and section 2.2.1 |
| How do REX2 and extended EVEX encode register numbers? | [Intel APX specification](https://cdrdv2-public.intel.com/861610/355828-007-intel-apx-spec.pdf), section 3.1.2 |
| Which GOT and TLS relocations describe APX operands? | [AMD64 psABI](https://gitlab.com/x86-psABIs/x86-64-ABI/-/jobs/artifacts/master/raw/x86-64-ABI/abi.pdf?job=build), section 4.4.1 |
| How does Darwin relocate 32-bit ARM code and mark Thumb functions? | Apple's [ARM relocations](https://github.com/apple-oss-distributions/cctools/blob/main/include/mach-o/arm/reloc.h), [symbol descriptors](https://github.com/apple-oss-distributions/cctools/blob/main/include/mach-o/nlist.h) and [ld64 object reader](https://github.com/apple-oss-distributions/ld64/blob/main/src/ld/parsers/macho_relocatable_file.cpp) |
| Which AArch64 system instructions take adjacent register pairs? | Arm DDI 0602 [MRRS](https://support.arm.com/documentation/ddi0602/2026-03/Base-Instructions/MRRS--Move-System-register-to-two-adjacent-general-purpose-registers-) and [SYSP](https://support.arm.com/documentation/111108/2026-03/Base-Instructions/SYSP--128-bit-system-instruction-) |
| Does GICR have a destination register? | Arm DDI 0601 defines [GICR CDIA](https://support.arm.com/documentation/ddi0601/2026-03/AArch64-Instructions/GICR-CDIA--Interrupt-Acknowledge-in-the-Current-Interrupt-Domain) as a SYSL alias. GNU as 2.47 clears the result bit. The [AArch64 tests](../tests/aarch64.rs) check both names against the architecture. |
| Which Thumb encodings accept SP or PC? | [Arm A32/T32 instruction set](https://developer.arm.com/documentation/ddi0597/latest/), the decode constraints for ADD, SUB, ADR, LDM, STM, LDR and STR |
| What do RISC-V relocation pairs and relaxation markers mean? | [RISC-V ELF psABI](https://riscv-non-isa.github.io/riscv-elf-psabi-doc/), chapters on relocations and linker relaxation |
| Which Arm register overlaps are constrained unpredictable? | [Arm A64 instruction set](https://developer.arm.com/documentation/ddi0602/latest/), shared decode for the relevant load or store |
| How does the linker identify exception tables and unwind functions? | [AAELF32](https://github.com/ARM-software/abi-aa/blob/main/aaelf32/aaelf32.rst) and [EHABI32](https://github.com/ARM-software/abi-aa/blob/main/ehabi32/ehabi32.rst) |
| What owns a grouped ELF section? | [ELF gABI section groups](https://gabi.xinuos.com/elf/03-sheader.html#section-groups) |
| What do the section attributes and indices mean? | [PE/COFF](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#section-flags), [LLVM address significance](https://llvm.org/docs/Extensions.html#sht-llvm-addrsig-section-address-significance-table) and [Apple Mach-O definitions](https://github.com/apple-oss-distributions/cctools/blob/main/include/mach-o/loader.h#L959-L970) |
| What syntax does the dialect define? | [GNU as](https://sourceware.org/binutils/docs/as/) and [NASM](https://www.nasm.us/doc/nasm03.html) |

## Building and testing

```console
$ cargo build --all-features --bin rsasm --example hexdump
$ cargo test --locked --all-features
$ tools/gas-diff/run.sh     # needs binutils
$ tools/mc-diff/run.sh      # needs llvm-mc and llvm-objcopy
$ tools/mc-diff/ehabi.sh    # live Clang++ Arm exception tables and optional relocatable links
$ tools/link-diff/run.sh    # needs cross binutils with ld
$ tools/flat-diff/run.sh    # needs cross binutils with ld, and llvm-mc
$ tools/xas-diff/run.sh     # needs tools/oracles/build.sh
$ tools/vobj-check/run.sh   # needs tools/oracles/build.sh vlink vasm-6502
$ tools/vasm-check/run.sh   # needs tools/oracles/build.sh vasm-all
$ tools/nasm-diff/run.sh    # tools/oracles/build.sh nasm x86_64-elf
$ tools/multiarch-diff/run.sh  # needs all of the above
$ tools/dwarf-diff/run.sh   # needs llvm-mc and tools/oracles/build.sh
$ tools/dwarf-diff/sframe.sh # checks linked stack traces with x86-64 GNU binutils supporting SFrame v3
$ tools/coff-diff/run.sh    # needs llvm-mc and tools/oracles/build.sh
$ tools/coff-diff/codeview.sh # live Clang and LLVM checks, optionally lld-link + llvm-pdbutil
$ tools/macho-diff/run.sh   # needs llvm-mc, llvm-readobj and llvm-objdump
```

To compare a specific release build, build the CLI and the byte-dump
example together. The GAS, LLVM and cross-binutils suites use the CLI for
objects and the example for instruction bytes. A partial override builds
the missing tool from the current checkout and prints a warning.

```sh
cargo build --release --all-features --bin rsasm --example hexdump
export RSASM="$PWD/target/release/rsasm"
export HEXDUMP="$PWD/target/release/examples/hexdump"
tools/gas-diff/run.sh
tools/mc-diff/run.sh x86-64
unset RSASM HEXDUMP
```

Adjust both paths if Cargo uses a different target directory. With all
required executables supplied, the comparison scripts skip the Cargo build.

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

Each script prints the number of comparisons it actually ran. Check the
summary and any missing-tool diagnostics. Some scripts support running a
subset locally. The CI workflow requires the pinned tools.

| Suite in `tools/` | What it checks |
|---|---|
| `gas-diff` | GNU as on 16-, 32- and 64-bit x86 in AT&T and Intel syntax |
| `mc-diff` | LLVM instructions and programs across several architectures, plus ELF relocation cases |
| [`xas-diff`](../tools/xas-diff/README.md) | Cross GNU as, vasm, ca65, AS and SDCC programs, including whole Arm objects, m68k processor variants and paired vendor syntax |
| `vasm-check` | Nonempty flat images for classic processor profiles |
| `flat-diff` | A flat image compared with one object linked by GNU ld at the same base address |
| `link-diff` | Interacting objects, final symbol addresses and linked bytes, including relaxed code and PE/COFF images |
| `vobj-check` | [VOBJ](vobj.md) and [o65](o65.md) modules linked by vlink, including a mixed rsasm and vasm 6502 link |
| `nasm-diff` | NASM flat programs, ELF32, ELF64, Win32 and Win64 objects, and independent checks of linked addresses |
| `multiarch-diff` | The program on each side of an `.arch` switch assembled for its own target |
| `dwarf-diff` | [Line, frame and compilation unit data](debug.md) with relocations, from hand-written sources and compiler output |
| `coff-diff` | [PE/COFF](coff.md) section characteristics and contents, symbols, auxiliary records, relocations and in-place addends |
| `macho-diff` | [Mach-O](macho.md) headers, load commands, sections, symbols and relocations. [Rust tests](../tests/macho.rs) also follow indirect symbol indices. |

### Inspecting an object

The `*-relocs.txt` corpora exercise section types, flags, sizes, alignment
and bytes, symbol bindings and visibility, and the offset, type, symbol
and addend of each relocation. [The ELF comparison script](../tools/mc-diff/canon.sh)
also reads `e_flags` and target metadata, including build attributes, MIPS
register and ABI descriptions, V850's `.note.renesas` and AVR's `.avr.prop`.
The Arm comparisons include local and mapping symbols. For RISC-V, the
LLVM comparison omits certain `R_RISCV_RELAX` markers. The
[RISC-V tests](../tests/riscv.rs) check those markers explicitly alongside
`R_RISCV_ALIGN` and the high and low halves of PC-relative addresses.

### Checking linked addresses

A field can be zero in two objects yet refer to different symbols. For
`link-diff`, assemble each translation unit separately, link with the same
script and compare the images and symbol tables. The programs cover
interworking, address halves, literal pools, weak and common symbols,
`.bss`, GOT and PLT entries, and thread-local access models. Targets
with linker relaxation get a second pass using `--relax` to exercise
branch shortening, alignment and differences between labels.

The [NASM PIC test](../tools/nasm-diff/pic.py) links an ELF client and
provider for i386 and x86-64. It computes the address formed by the
instructions and compares it with `_GLOBAL_OFFSET_TABLE_` in the linked
symbol table. A reference to a GOT entry can look plausible while missing
the base. The same test checks a local data offset and the thread-pointer
offset after initial-exec TLS relaxation. The full NASM suite runs these
checks when the `x86_64-elf` binutils are installed.

For a retro processor, [the vlink checks](../tools/vobj-check/run.sh)
assemble the caller and callee separately and compare the linked bytes
with a flat assembly at a nonzero address. The 6502 case also checks
a hand-decoded image with a carry from the low byte into the high byte.
On μnSP the linker counts words and the flat image counts bytes.

## Fuzzing and table generation

Run `tools/fuzz/run.sh --list` to see the current generators and counts.
The regular CI job runs the full list with seed 1. Nightly CI distributes
the list round-robin across four jobs. Each fuzzer runs once with the UTC
date as its seed and ten times its usual case count. The log shows the
seed and count as each fuzzer starts. Missing or empty results fail the
job. The [fuzzing guide](../tools/fuzz/README.md)
lists the inputs, comparison tools and commands for reproducing a finding.

Generators draw from ISA manuals, opcode tables, disassembled random
words and whole programs. Some generators and encoders share a table,
so check failures and suspicious agreements against the instruction
description. Two examples show why this matters.

- Intel's [8080/8085 byte expression rule](retro-variants.md#z80-family)
  permits a 16-bit value with high byte `00H` or `FFH`. The fuzzer sends
  `MVI A,-129` to rsasm and the equivalent unsigned byte `127` to AS,
  which rejects the signed spelling. Both images must contain `3e 7f`.
- Thumb `ldm.n sp, {r8}` has no legal encoding. The 16-bit SP-relative
  LDR field holds only R0–R7, and wide LDM requires two or more registers.
  GNU as 2.47 can encode R0 and LLVM 22 can emit a wide one-register LDM.
  Without `.n`, rsasm emits `ldr.w r8, [sp]` (`dd f8 00 80`). The
  [Arm fuzzer](../tools/fuzz/arm.py) derives the legal encodings directly,
  even when all tools agree. It also checks PC-relative arithmetic.
  For `sub r12, pc, #-1`, ADR must use the word-aligned PC. A modified
  immediate with Rn equal to 15 is unpredictable.

### Generated instruction tables

The [table guide](../tools/tables/README.md) describes how to regenerate
and check the tables. The x86 SIMD and m68k generators use GNU opcode
tables. Check widths and operand constraints independently, especially
EVEX scaled displacements and the CPU models that allow an m68k form.

For AArch64, `tools/tables/aarch64.py` disassembles random words with
llvm-mc and changes one operand at a time to measure where its bits go.
The resulting `src/arch/aarch64/table_data.rs` has corresponding corpora
in `tools/mc-diff/aarch64-{simd,sve,gp}-words.txt`. The general-purpose
corpus includes exclusives, acquire and release operations, atomics,
pointer authentication, memory tagging, CRC32 and unprivileged loads
and stores. Floating-point atomics belong to the SIMD corpus.

Handwritten encoders in `insn.rs` handle relationships between operands.
For example, `bfc` bounds the sum of its offset and width. The first
register of an eight-register `ld64b` or `st64b` group must be even and
at most `x22`. FEAT_MOPS needs three distinct registers, and FEAT_CMPBR
needs a branch fixup.

Run `python3 tools/tables/aarch64.py check` to check the table against
llvm-mc. The [AArch64 fuzzer](../tools/fuzz/aarch64.py) also mutates
disassembled instructions. Several classes need a separate check.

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

For system instructions, `tools/tables/aarch64-sys.py` reads names from
binutils' `opcodes/aarch64-sys-regs.def` and `aarch64_sys_regs_*` arrays.
It writes `src/arch/aarch64/sysreg_data.rs` and splits test cases between
LLVM and GNU as according to the names each accepts. A write to a read-only
system register produces a warning.

AArch64 literal pools follow GNU syntax. For example, `ldr x0, =1` loads
from a pool. Entries are grouped by width, aligned and shared between loads
of the same value. `tools/xas-diff/aarch64-relocs.txt` checks mapping symbols
and relocations, and `tools/flat-diff/aarch64-gas.txt` checks linked images.

`tools/tables/arm.py` reads the A32, narrow Thumb, wide Thumb, coprocessor
and NEON tables in `opcodes/arm-dis.c`. It accounts for generated forms,
handwritten encoders, disassembly-only spellings and unsupported features.
An unclassified row is an error. The generator uses additional constraints
from GNU as and the architecture manual, including register classes and
immediate widths. Run `python3 tools/tables/arm.py check` to verify the generated
table and [the Arm tests](../tests/arm.rs) to verify instruction fields.

### PowerPC

`tools/tables/powerpc.py` generates `src/arch/powerpc/vector.rs` and the
PowerPC comparison corpora from the binutils opcode table. The fuzzer
checks AltiVec, VSX and POWER8–10 instructions. The
[modern PowerPC tests](../tests/powerpc_modern.rs) use
[Power ISA 3.1C and the approved OpenPOWER RFCs](https://openpower.foundation/specifications/isa/)
to check operand restrictions and the ordering of fields.

* Power ISA 3.1C Book I, Figure 2.7 defines the BH target hint.
  `bctar` and `bcctr` take 0 or 3. Only `bclr` accepts 1. The direction
  suffix (`+` or `-`) sets BO independently of the target hint.
* For quadword loads, the even target register must differ from the
  base and index, including the case of register zero. Book I §3.3 and
  Book II §4.6 specify this restriction. GNU as checks it and LLVM 22
  accepts the overlap. Omitting both the base and R on a prefixed load
  or store selects PC-relative addressing, so `plq 2,16` means
  `plq 2,16(0),1`.
* For the hash load and store instructions, the offset must be a
  multiple of eight in the range −512 to −8 and the base cannot be
  register zero. For example, `hashst 0,-8(1)` writes the high bit
  of the scaled offset into the low bit of the instruction.
* Book II §4.6 defines the function codes for `lwat`, `ldat`, `stwat`
  and `stdat`, and the selectors for `sync` and `wait`. For example,
  `wait 2,0` is a short wait. LLVM 22 also encodes reserved wait
  selectors. rsasm and GNU as reject them.
* The generic targets accept privileged and hypervisor instructions such
  as `stop`, `slbieg`, `tlbiel` and `rfscv`. The assembler checks their
  operands. Execution requires appropriate processor and privilege levels.
  [Classic profiles](classic-variants.md) have separate encodings for
  instructions such as `wait` on e500mc.
* PowerPC ELF32 uses a four-byte relocation even in `.quad x@tprel`.
  The data item has four leading zero bytes. An explicit TLS halfword,
  such as `.long x@dtprel@ha`, likewise occupies the low two bytes.
* A prefixed instruction always emits the prefix first. A halfword
  relocation on the suffix, such as `paddi 3,13,x@tprel@l`, starts at
  offset 6 in big-endian code and offset 4 in little-endian code.
  GNU as 2.47 uses offset 0 for the latter, which changes the prefix
  when linked. The little-endian Rust test checks the suffix directly.
  A plain `x@tprel` instead requests the full 34-bit field, with the
  relocation at the start of the instruction.
* For a symbolic address in a prefixed instruction, `@l`, `@h` and
  `@ha` select `D34_LO`, `D34_HI30` and `D34_HA30`. The adjusted high
  part includes a carry from bit 33. On literal constants the suffixes
  retain GNU as's signed 16-bit extraction rules.
* The decimal floating-point instructions in Book I chapter 5 operate on
  FPRs. A decimal128 operand uses an even-odd pair. Some instructions mix
  widths, as in `drrndq f6,f3,f30,3` where only `f6` and `f30` name pairs.
* In Book I §7.6.2.12, accumulator `aN` overlaps `vs(4*N)` through
  `vs(4*N+3)`. For example, `xvi8ger4 a1,vs3,vs63` is valid and
  `xvi8ger4 a1,vs4,vs63` is invalid. The `dm` and `pmdm` forms defined
  by RFC02653 have independent registers.
* RFC02657 defines `xxaes*` and `xxgfmul128*`. The AES mode uses bit
  15 as its high bit and bit 20 as its low bit. LLVM 22 exchanges them.
  The GNU as corpus covers all modes, including the 192- and 256-bit
  encodings where the tools differ.

## Interpreting differences

Record the applicable rule beside each permitted difference. A few
common cases are worth checking before comparing complete images.

- **Padding.** GNU as chooses x86 no-op sequences according to `-mtune`.
  Check that the instructions have no side effects and that the next
  instruction has the requested alignment.
- **Branch length.** An assembler producing an object may need a long
  branch between sections. For a flat image rsasm knows the addresses
  of both sections and can select a shorter branch. The flat corpora
  specify widths where that choice would change the comparison.
- **Arm interworking.** Check mapping symbols, Thumb function markers and
  the final destination of any branch the linker changes to `blx`.
  Some offsets depend on where the linker places another section.
- **Thumb spellings.** A source-level `adds r0, r0, #1` keeps the
  three-operand encoding in rsasm. GNU as can select the two-operand
  encoding with a wider immediate field. Both update the same flags.
- **Vector operands.** Check each instruction’s register class,
  predication rules and element width. A tool can accept a suffix it
  silently drops, or truncate an out-of-range immediate. See the
  [cross-assembler guide](../tools/xas-diff/README.md).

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

To measure an existing assembly file, pass `--input`. Both builds read
the original path, so relative includes keep working. The default is
`--64`. Use `--flags` to choose another mode or architecture.

```sh
gcc -O2 -g -S source.c -o /tmp/source.s
tools/bench.py /tmp/rsasm-before target/release/rsasm --input /tmp/source.s
tools/bench.py /tmp/rsasm-before target/release/rsasm --input example.s --flags="-a arm"
```

If a change reorders COFF symbol or string tables, use `--canonical-coff`.
For the `coff` and `comdat` workloads this checks section bytes and flags,
symbols, auxiliary records and relocations with `llvm-readobj` during
warm-up. Each subsequent output must match its own build's checked object
byte for byte. All other workloads keep the default byte comparison.

Large fills and repeated data also measure filesystem throughput.
To check how much it contributes, rerun those cases with a temporary
directory on a RAM-backed filesystem that has room for both outputs.

```sh
TMPDIR=/dev/shm tools/bench.py /tmp/rsasm-before target/release/rsasm \
    --size 24000 --runs 13 --case fill --case repeat --case pattern
```
