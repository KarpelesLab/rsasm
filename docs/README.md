# rsasm documentation

[Project overview and installation](../README.md) · [Rust API reference](https://docs.rs/rsasm)

## Assembling a program

- [Command line and Rust API](usage.md) covers target triples, options, Cargo features and embedding rsasm.
- [Architectures](architectures.md) lists the CPUs and extensions each backend handles. Check [limitations](limitations.md) for missing features and syntax restrictions.
- [Dialects](dialects.md) covers [GNU as](dialects.md#gnu-as), [Motorola](dialects.md#motorola), [8-bit](dialects.md#the-8-bit-dialect), [Renesas](dialects.md#renesas-cc-rl-cc-rh-and-cc-rx) and [NASM](dialects.md#nasm) sources.
- [Multi-architecture files](multiarch.md) explains how to use several backends within one source file.
- [Flat images](usage.md#flat-images) explains load addresses, alignment, section placement and Intel HEX.

## Object files and linking

| Guide | Topics |
|---|---|
| [ELF](elf.md) | Sections, COMDAT groups, relocations, address significance, Arm EHABI |
| [PE/COFF](coff.md) | Windows sections, symbols, CodeView and x86-64 unwind records |
| [Mach-O](macho.md) | Darwin symbols, deployment targets and [compact unwind](macho.md#compact-unwind) |
| [Debug information](debug.md) | DWARF, source locations and call frame information |
| [Linking](linking.md) | Executables and shared libraries with qld, supported targets and relocations |

## Development

- [Design](design.md) follows a statement from the lexer to the output writer and describes [how to add an architecture](design.md#adding-an-architecture).
- [Verification](verification.md) explains how to check an encoding against [primary specifications](verification.md#primary-specifications), inspect linked output and run the comparison suites.
- [Instruction table generation](../tools/tables/README.md) and [fuzzing](../tools/fuzz/README.md) describe the tools used to exercise each backend.
