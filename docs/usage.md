# Command line and Rust API

[Documentation](README.md) · [Project overview](../README.md)

## Response files

`rsasm @options.rsp` inserts arguments from a UTF-8 file at that position
in the command line. This example reads two sources and writes one object.

```text
--64 --noexecstack
-o "build output/program.o"
"first file.s" @more.rsp
```

Here `more.rsp` could contain `second.s`. Relative paths use the working
directory, including paths to nested response files. Whitespace separates
arguments. Single and double quotes group words. A backslash outside
quotes escapes the next character or continues a line.

Use `--` before a literal filename such as `@file.s`. A missing response
file also leaves the argument intact. The driver reports cycles, malformed
quotes and attempts to expand more than 2,000 files.

## Choosing a target

Use `-a` for a backend name or a triple. Without it, rsasm selects the host
backend if compiled in, then falls back to the first available one. A
hyphenated name such as `x86-64-linux-gnu` selects the longest matching
backend, here `x86-64`. A Darwin triple selects Mach-O and a Windows triple
selects COFF. An explicit `-f` overrides that format.

With no `-a`, the `elf32` and `win32` formats select i386, `elf64` and
`win64` select x86-64, and `elfx32` selects the [x32 ABI](elf.md#x32-abi)
in builds with x86 support. With an explicit target,
the requested width must match the target. NASM flat images default to
16-bit mode. The [RISC-V backends](riscv.md) default to IMAFDC with a
double-float ABI. Select an ISA with `-march=rv32imac` or `-march=rv64gc`.
A complete ISA or profile also works as the target name, for example
`-a rv32i`, `-a rv64g` or `-a rva23u64`. An explicit `-march` takes
precedence and must have the same register width.

MIPS targets support both byte orders for every ABI. The suffix `el`
selects little endian. Use `mips` for o32, `mipsn32` for n32, or `mips64`
for n64. A triple such as `mips64el-unknown-linux-gnuabin32` selects n32.
Override the ABI with `-mabi=32`, `-mabi=n32` or `-mabi=64` (also `-32`,
`-n32` or `-64`). n32 uses 64-bit registers and 32-bit pointers, so
`-f elf32` is the matching format. See [MIPS](mips.md) for ISA options,
register names and floating-point modes.

## Using rsasm with GCC on x86-64 Linux

GCC looks for a program named `as` in the directory given by `-B`. With
`rsasm` on your path, you can select it for one Cargo build that uses
the `cc` crate, including native code in `ring` and `aws-lc-sys`.

```sh
as_dir=$(mktemp -d)
ln -s "$(command -v rsasm)" "$as_dir/as"
CC=gcc CFLAGS="-B$as_dir/ ${CFLAGS:-}" cargo build --release
```

GCC can pipe assembly directly to rsasm with `-pipe`. Its `-w` option
passes `-W` to the assembler. Use `--warn` to undo `-W` or `--no-warn`.
With `--fatal-warnings`, a visible assembly warning prevents output.
Clang can use the same directory with `-B` and `-fno-integrated-as`.

Oversized integer constants in GNU data directives normally stop assembly.
For example, some versions of Clang emit `.byte 800` in debug information
for `_BitInt`. Use `-Wa,--warn-truncate` with the external assembler to
keep the low byte (`0x20`) and issue a warning. The affected debug entry
can lose information or become unreadable. The Rust equivalent is
`Options::new().with_warn_truncate(true)`. See the
[GNU data directive rules](dialects.md#gnu-as).

GCC preprocesses `.S` files and passes `--64` to rsasm for x86-64,
`--32` for i386 and `--x32` for `-mx32`. An explicit `-a` target must
support the selected mode. See the
[ELF stack marker](elf.md#sections-and-groups) and
[debug path mapping](debug.md#reproducible-source-paths) options.

## Shell pipelines

Use `-` for one input and `-o -` for binary output on standard output.
Inputs share symbols and are assembled in command-line order. Diagnostics
go to standard error. Add `--hex` for a printable byte dump. Put `--` before
paths that start with a dash.

In GNU mode, `.print "message"` sends the string and a newline to standard
output. With `-o -` or `--hex`, the message goes to standard error so it
cannot enter the output data. The Rust API collects these bytes in
`Assembler::print_output()`.

```sh
printf 'mov $42, %%eax\nret\n' | rsasm -a x86-64 -f bin -o - - | od -An -tx1
```

This prints `b8 2a 00 00 00 c3`. In Rust, pass a reader to
`Assembler::assemble_reader` with a source name for diagnostics and includes.

## Output

| Format | Result | Guide |
|---|---|---|
| `elf` (default), `elf32`, `elf64`, `elfx32` | Relocatable object with target-specific metadata | [ELF](elf.md) |
| `coff`, `win32`, `win64` | Windows object for i386, x86-64 or ARM64 | [PE/COFF](coff.md) |
| `macho` | Darwin object for i386, x86-64, ARMv7, Thumb-2 or arm64 | [Mach-O](macho.md) |
| `omf`, `omf16`, `omf32` | 16-bit or 32-bit x86 relocatable module | [OMF](omf.md) |
| `o65` | Relocatable 6502-family object | [o65](o65.md) |
| `vobj` | Relocatable object for retro processors | [VOBJ](vobj.md) |
| `bin`, `ihex` | Binary image or Intel HEX records | [Flat images](#flat-images) |
| `--link` with `bin`, `ihex`, `srec` or `hunk` | Linked firmware or an AmigaDOS load file | [Linked images](linking.md#firmware-and-amiga-images) |
| `--link` | Executable or library for supported ELF, PE and Mach-O targets | [Linking](linking.md) |

Use `--no-pad-sections` to save space when a target normally rounds up
section sizes, for example on AVR or MSP430. The section's start alignment
and explicit alignment directives within it are unchanged. Arm code still
gets its target-specific end alignment of up to four bytes.

## Flat images

`--base` sets the initial address for `bin` and `ihex`. Giving a base,
including zero, is an error with object output or `--link`. Use a [linker
script](linking.md#firmware-and-amiga-images) for linked images. The assembler
resolves references during layout. An unresolved external reference
requires an object and a linker.

Layout skips non-allocatable sections when any allocatable section has
content. A file containing only non-allocatable data uses those sections.
Overlaps are errors. Gaps become zero bytes and a trailing `.bss` adds no
file bytes. Intel HEX encodes the same image at its load address, up to
the 32-bit address limit.

NASM `org` sets the origin *before* alignment. For example, `org 0x1001`
followed by `align 16` places the first aligned byte at file offset 15.
Other dialects start the image at the lowest selected section address
after alignment. The [8-bit dialect](dialects.md#the-8-bit-dialect) lets
an initial `ORG` set that address separately for each section.

## Options

```text
rsasm [options] [input.s ...]

options:
  @file              read additional arguments from a response file
  -                  read standard input (also the default with no files)
  -v, -V             print the version to stderr and continue
      --version      print the version and exit
  -W, --no-warn      suppress assembly warnings
      --warn         restore assembly warnings
      --warn-truncate
                     warn and truncate oversized GNU integer data constants
      --fatal-warnings
                     fail assembly if any warnings are issued
  --                 treat all following arguments as input paths
  -o <file>          write output to <file> (default: a.out), or - for stdout
  -a, --arch <name>  target architecture (default: the host, if supported),
                     or a target triple: `x86_64-apple-macos` also picks
                     Mach-O output, `x86_64-pc-windows-msvc` PE/COFF.
                     A Darwin triple can also set the deployment target,
                     e.g. `x86_64-apple-macos10.6`, `arm64-apple-ios17`
                     or `arm64-apple-ios17-simulator`
      --32, --64, --x32
                     select i386, x86-64 or the x32 ABI, as requested by GCC
  -L, --keep-locals  retain named .L locals in ELF (use the long form with --link)
      --strip-local-absolute
                     drop unneeded local absolute symbols from ELF
      --elf-stt-common=yes|no
                     emit ELF common blocks as STT_COMMON or STT_OBJECT (default)
      --sectname-subst
                     expand %S to the current section in GNU ELF section names
      --alternate    start in GNU .altmacro mode
      --reloc-section-sym=all|internal|none
                     replace eligible local ELF relocation targets with section
                     symbols for all labels (default), internal labels or none
      --size-check=error|warning
                     diagnose nonconstant ELF .size expressions (default error)
      --no-pad-sections
                     omit optional padding at the end of a section
      --noexecstack, --execstack
                     ELF: mark whether the object needs an executable stack
  -f, --format <fmt> output format: elf (default), elf32, elf64, elfx32, coff,
                     win64, win32, macho, vobj, o65, omf, omf16, omf32, bin or ihex.
                     NASM also accepts obj for OMF. An explicit word size
                     must agree with the selected architecture
  -mbig-obj          force COFF BigObj output (automatic above 65,279 sections)
  -s, --syntax <s>   initial operand syntax: att (default) or intel
  -d, --dialect <d>  source dialect: gas, nasm, motorola, renesas (CA78K0),
                     ccrl (Renesas CC-RL), ccrh (Renesas CC-RH),
                     ccrx (Renesas CC-RX), avrasm2 (Microchip AVR),
                     macro11 (DEC PDP-11)
                     or 8bit (e.g. 6502, Z80, 6809)
                     (default: the architecture's usual one)
      --march=<name> select the instruction set on targets with CPU profiles
                     (e.g. armv4t, armv9.5-a+sve2+nolse, 68040 or booke).
                     The GNU spelling -march=<name> also works
      --mcpu=<name>  select a processor for the current target. This takes
                     precedence over --march
      --mfpu=<name>  ARM: the floating-point and SIMD unit, `neon-vfpv4`
      --mimplicit-it=<m>
                     ARM: when a conditional Thumb instruction with no `it`
                     block of its own gets one made up for it -- never, arm
                     (default), thumb or always -- spelled as GNU as spells
                     it, `-mimplicit-it=<m>`, as well
  -O, -O0, -O1, -O2, -Os
                     x86: basic, off (default), basic, speed or size rewrites
  -msyntax=att|intel x86: set operand order, requiring % on registers
  -mnaked-reg        x86: allow registers without %
  -mindex-reg        x86: allow the EIZ and RIZ pseudo-index registers
  -muse-unaligned-vector-move
                     x86: use unaligned SIMD move instructions
  -madd-bnd-prefix   x86: prefix near branches with BND
  -mshared           x86: keep relocations on jumps to preemptible globals
  -momit-lock-prefix=yes|no
                     x86: omit explicit LOCK prefixes (default no)
  -mfence-as-lock-add=yes|no
                     x86: use a locked stack add for memory fences (default no)
  -mrelax-relocations=yes|no
                     Allow the linker to relax x86 GOT references (default yes)
  -mrelax, -mno-relax
                     RISC-V: enable (default) or disable linker relaxation
  -mcsr-check, -mno-csr-check
                     RISC-V: warn about unavailable or read-only CSRs (off by default)
  -fpic, -fno-pic    RISC-V: use GOT loads for `la` or direct PC-relative
                     addresses (default). -fPIC is also accepted
  -TSO, -PSO, -RMO   SPARC V9: ELF memory ordering (default TSO)
  -pid[=16|32], -nouse_pid_register, -fint_register=<0..4>
                     RX: enable or reserve the PID register (R13 down to R9)
  -mgcc-isr          AVR: synthesize interrupt prologues and epilogues
  -mall-opcodes      AVR: accept instructions outside the selected core
  -mrmw              AVR: enable atomic read-modify-write instructions
  -mno-skip-bug      AVR: suppress skip-over-two-word warnings
  -mno-wrap          AVR: reject out-of-range relative jumps and calls
  -mlink-relax, -mno-link-relax
                     AVR: prepare objects for linker relaxation (default on)
  -mno-dollar-line-separator
                     AVR: allow $ in names instead of separating statements
  -mn / -mN          MSP430: insert NOPs around interrupt changes (default off)
  -my / -mY          MSP430: warn about these NOPs (default on)
  -mu / -mU          MSP430: include uncertain interrupt changes (default on)
  -msilicon-errata=<list>, -msilicon-errata-warn=<list>
                     MSP430: fix or warn for CPU4, CPU8, CPU11, CPU12,
                     CPU13 and CPU19 (comma-separated)
  -mP, -mQ           MSP430: accept polymorphic branches (default) and
                     optionally shorten branches and MOVX.A instructions
  -mmcu=<device>     AVR or MSP430: select a core by device name
  -ml                MSP430: large code and data models (default small)
  -mdata-region=<r>  MSP430: lower (default), upper, either or none
  -mabi=<abi>        MIPS ABI, 32 (o32), n32 or 64 (n64)
  -mips<isa>         MIPS ISA, e.g. -mips32r2 or -mips64r6
  -msoft-float       MIPS floating-point ABI, also -mhard-float,
                     -msingle-float, -mdouble-float, -mfp32, -mfp64, -mfpxx
  -KPIC              MIPS: use GOT loads and indirect calls
                     SPARC: select GOT and PLT relocations (also -K PIC)
  -I <dir>           add <dir> to the .include search path
  -D <sym>[=<val>]   define <sym> before assembling (default value 1)
      --defsym <sym>=<val>
                     define a symbol before assembling
      --base <addr>  base address for `bin` and `ihex` output (default 0)
      --hex          print the output as hex instead of writing a file
  -g                 write source lines as DWARF or OMF LINNUM records
      --gdwarf-<n>, -gdwarf-<n>
                     the same, as DWARF version <n> (2 to 5). The version
                     also applies to `.loc` source
      --gdwarf-sections
                     split ELF line programs by code section for GNU ld
      --gdwarf-cie-version=<n>
                     choose DWARF frame CIE version 1, 3 or 4
      --gsframe[=yes|no], --gsframe-3
                     generate SFrame v3 stack traces from x86-64 ELF CFI
      --dwarf64      use 64-bit DWARF offsets (64-bit ELF or Mach-O,
                     version 3 or newer). --dwarf32 restores the default
      --debug-names  index source labels and functions in DWARF 5
      --debug-macro  record macro definitions and includes in DWARF 5
      --debug-prefix-map OLD=NEW
                     replace a directory prefix in generated DWARF paths
      --compress-debug-sections[=<type>]
                     compress ELF debug sections with zlib (default for
                     this flag), zlib-gabi, zlib-gnu, zstd or none
      --nocompress-debug-sections
                     disable debug compression (default)
      --list-arch    list the architectures this build supports
      --no-color     do not colorize diagnostics
  -h, --help         show this message

linking (ELF, PE/COFF and Mach-O):
      --link         link assembled objects in memory
      --oformat <fmt>
                     link ELF to binary, ihex, srec or amigahunk (m68k)
                     -f bin, ihex, srec and hunk also work with --link
  -T, --script <file>
                     apply a linker script to ELF input
      --gc-sections  discard unreferenced sections during linking
  -e, --entry <sym>  entry symbol (ELF: _start, Mach-O: _main, PE: CRT startup)
  -l <name>          link against lib<name>; `-l:<file>` names a file in the
                     search path, which is how `crt1.o` is reached
  -L <dir>           add <dir> to the library search path
      --dynamic-linker <path>
                     record <path> as the program interpreter
      -shared        link a shared library, DLL or dylib
      -bundle        link a Mach-O bundle
      -pie           link a position-independent executable
```

## Cargo features

Architectures are cargo features, all on by default — `x86`, `aarch64`, `arm`,
`riscv`, `powerpc`, `mips`, `sparc`, `retro` ([retro targets](architectures.md#processor-selection) and [8051/8052](dialects.md#intel-8051-and-8052)),
`m68k`, `superh`, `rx`, `rl78`, `v850`, `k78`, `avr` and `msp430` — and so is
`link`, described in [Linking](linking.md). This example selects two backends.

```console
$ cargo build --no-default-features --features x86,aarch64
```

## As a library

```rust
use rsasm::assembler::{Assembler, Options};
use rsasm::lexer::Dialect;
use rsasm::section::SectionId;
use rsasm::{arch, output};

let options = Options::new()
    .with_dialect(Dialect::Gas)
    .with_include_path("include");

let mut asm = Assembler::new(arch::lookup("x86-64").unwrap(), options);
asm.assemble_str("example.s", "movq %rbx, %rax\nret\n");
if !asm.finish() || asm.diags().has_errors() {
    eprint!("{}", asm.diags().render(asm.source_map(), false));
} else {
    let text = asm.section_bytes(SectionId(0));
    assert_eq!(text, [0x48, 0x89, 0xd8, 0xc3]);
    let object = output::elf::build(&asm).unwrap();
    assert_eq!(&object[..4], b"\x7fELF");
}
```

The public API includes `Assembler` and the methods that drive
it, `Options` and its `with_*` builders, `output::Format` and the writers'
`build`, `arch::lookup` with the `Architecture` trait, `section::SectionId`,
the diagnostics types, `lexer::Dialect`, and — with the `link` feature —
`link::link` and what it takes. Everything else — the opcode
tables, the operand parsers, the expression arena, the macro engine, the
layout — is an implementation detail and is not documented on docs.rs; see
"What is public API" there for the exact list. `Options` and the other types
that will keep growing are `#[non_exhaustive]`, so build them with their
constructors rather than with a struct literal. `Architecture` is sealed: only
the crate's own backends implement it, and only its methods that describe the
target are API. An `Assembler` is `Send`.

The default `Options` select relocatable ELF. Call `with_format` before
assembling to choose both the format and its layout. For example, use
`Options::new().with_format(output::Format::Binary).with_base_addr(0x7c00)`
with `output::raw::build`. Use `Format::IntelHex` with
`output::ihex::build`. A later `with_relocatable` overrides that choice.
Writers reject incompatible layouts. Check `finish()` before writing.

For RISC-V, the initial linker relaxation and position-independent
addressing settings can also be selected through the Rust API.
The following options correspond to `-mno-relax -fpic`.

```rust
use rsasm::{arch::TargetFlag, assembler::Options};

let options = Options::new()
    .with_target_flag(TargetFlag::Relax(false))
    .with_target_flag(TargetFlag::Pic(true));
```

The last setting for each flag wins. The source can change both settings
locally with `.option`. Supplying an unsupported flag to a backend produces
a diagnostic when the assembler is created.
