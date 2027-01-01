# rsasm

[![CI](https://github.com/KarpelesLab/rsasm/actions/workflows/ci.yml/badge.svg)](https://github.com/KarpelesLab/rsasm/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/rsasm.svg)](https://crates.io/crates/rsasm)
[![docs.rs](https://img.shields.io/docsrs/rsasm)](https://docs.rs/rsasm)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

rsasm is a Rust assembler with a command-line tool and a library. It reads
GNU as, NASM, Motorola, Renesas, MACRO-11, AVRASM2 and 8-bit assembly. You can switch CPUs
within one source file and write an object file or a loadable image.

## Install

```sh
cargo install rsasm
```

[Prebuilt binaries](https://github.com/KarpelesLab/rsasm/releases) are
available for Linux, macOS and Windows. Linux releases after v0.1.3 use
[fullrust](https://github.com/KarpelesLab/fullrust) for fully static
x86-64 and AArch64 binaries. The archives include the [guides](docs/README.md)
and [example programs](tools/vasm-check/cases). Building from source
requires Rust 1.95 or newer.

## Quick start

From a checkout on x86-64 Linux, build and run [hello.s](examples/hello.s)
with the built-in linker.

```sh
rsasm -a x86-64 --link -o hello examples/hello.s
./hello
# Hello from rsasm!
```

For a relocatable object, omit `--link`. To inspect machine code without
writing a file, use `--hex` with `-f bin`.

```sh
rsasm -a x86-64 -o hello.o examples/hello.s
printf 'bits 64\nmov eax, 42\nret\n' | rsasm -a x86-64 -d nasm -f bin --hex -
# b8 2a 00 00 00 c3
```

## Targets and formats

`rsasm --list-arch` shows the targets in your build. The default includes
x86, Arm, AArch64, RISC-V, POWER and PowerPC, MIPS, SPARC, m68k, ColdFire,
SuperH and [embedded and retro processors](docs/architectures.md#processor-selection).

| To produce | Use |
|---|---|
| ELF object | `-f elf` (default) |
| Windows or Darwin object | `-f coff` or `-f macho` |
| 16-bit or 32-bit x86 OMF | [`-f omf`](docs/omf.md) |
| Retro object for vlink | [`-f vobj`](docs/vobj.md) or [`-f o65`](docs/o65.md) |
| Flat binary or Intel HEX | `-f bin` or `-f ihex`, optionally with `--base` |
| Linked firmware or AmigaDOS image | [`--link` with `bin`, `ihex`, `srec` or `hunk`](docs/linking.md#firmware-and-amiga-images) |
| Executable or shared library | [`--link`](docs/linking.md) with ELF, PE/COFF or Mach-O |

## Documentation

- [Command line and Rust API](docs/usage.md) · [API reference](https://docs.rs/rsasm)
- [Architectures](docs/architectures.md) · [Supported dialects](docs/dialects.md) · [Known limitations](docs/limitations.md)
- [Mixing architectures](docs/multiarch.md) · [Objects, debugging and linking](docs/README.md#object-files-and-linking)
- [Design](docs/design.md) · [Testing against specifications and other tools](docs/verification.md)

## Development

```sh
cargo build --release
cargo test --all-features
cargo build --no-default-features --features x86,aarch64
```

Each backend is a Cargo feature. Disable the default features and select
only the CPUs you need for a dependency-free build. The optional `link`
and [`compression`](docs/debug.md#elf-debug-compression) features both
use [qld](https://github.com/KarpelesLab/qld).

Released under the [MIT license](LICENSE).
