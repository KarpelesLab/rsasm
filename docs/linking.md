# Linking

[Documentation](README.md) · [Project overview](../README.md)

Use `--link` to produce an executable in the same process with
[qld](https://github.com/KarpelesLab/qld). This example runs on x86-64 Linux.

```console
$ rsasm -a x86-64 --link -o hello examples/hello.s
$ ./hello
Hello from rsasm!
```

rsasm passes the object to qld in memory and receives the linked bytes
in the same process. Linker diagnostics go to standard error. If the
link fails, rsasm returns a nonzero exit status and leaves the output
path untouched.

```console
$ rsasm --link -o bad bad.s
error: bad.o:(.text+0x1): undefined symbol: nowhere
rsasm: link failed: 1 error
```

## Libraries

Use `-L` to add a search directory and `-l` to name a library.
`-l:<file>` searches for an exact file name, including startup objects.
For example, a dynamically linked x86-64 Linux program using glibc
might use the following command. Adjust the paths for your system.

```console
$ rsasm --link -o hi -L/usr/lib64 --dynamic-linker /lib64/ld-linux-x86-64.so.2 \
    -l:crt1.o -l:crti.o -lc -l:crtn.o hi.s
```

The libraries are searched after the assembled object, in the order they were
given.

## Targets and entry points

`--link` uses the selected object format internally. Choose it with `-f` or
a target triple. Use `-e symbol` to override the default entry point.

| Format | Targets rsasm can assemble and link | Default entry |
|---|---|---|
| ELF | i386, x86-64, x32, Arm and Thumb, AArch64, RISC-V 32/64, PowerPC64 BE/LE, m68k | `_start` |
| PE32 | i386 (`-f win32`) | CRT startup |
| PE32+ | x86-64, ARM64 | CRT startup |
| Mach-O | x86-64, arm64 | `_main` |

```sh
rsasm --link -a riscv64 -o program start.s
rsasm --link -f win32 -e entry -o program.exe start.s
rsasm --link -a arm64-apple-macos13.1 -shared -o libexample.dylib example.s
```

ELF defaults to a static executable. Use `-pie` for a position-independent
executable, or `-shared` for a shared object. `--dynamic-linker` selects
the ELF interpreter for a dynamic executable or PIE. Mark a Thumb entry
with `.thumb_func` to set bit zero in the entry address.

PE uses the MinGW conventions. For freestanding assembly use `-e` with
the exact symbol spelling in the object. Use `-shared` to produce a DLL.

Mach-O executables use PIE. qld reads the deployment target from the
object. Use `-shared` for a dylib or `-bundle` for a loadable bundle.
The output path supplies the default dylib install name. For programs
that use the Apple runtime, pass the SDK library directory with `-L`
and link `-lSystem`.

The Rust API accepts object bytes through `rsasm::link::link`. Set
`Options::with_target` for PE and Mach-O. For ELF the linker reads the
class, byte order and machine from the object. A linker target does
not imply an assembly backend. For example, qld can link existing
s390x and LoongArch64 ELF objects, but rsasm has no instruction encoder
for them.

## Firmware and Amiga images

With `--link`, `-f bin` and `-f ihex` assemble an ELF object in memory and
let qld apply relocations and resolve library references. The same path
supports Motorola S-records and AmigaDOS load files.

| Output | Short form | Equivalent linker option |
|---|---|---|
| Raw binary | `-f bin` | `--oformat binary` |
| Intel HEX | `-f ihex` | `--oformat ihex` |
| Motorola S-record | `-f srec` | `--oformat srec` |
| AmigaDOS Hunk | `-f hunk` | `--oformat amigahunk` |

These options require a static link and one of the ELF targets above.
Use `-T file.ld` or `--script file.ld` to set addresses and section
placement. Without a script, qld uses the target's default layout.
`--gc-sections` drops unreferenced sections. Mark the entry with
`ENTRY(symbol)` or `-e symbol` and use `KEEP` for sections such as interrupt
vectors that are reached only by hardware.

For example, this [script](../tests/cli/rom.ld) places `.text` at `0x8000`
and `.data` at `0x8010`. The first word holds the relocated address of
`payload`.

```sh
printf '.globl reset\nreset: .long payload\n.data\npayload: .long 0x12345678\n' |
  rsasm --32 --link -T tests/cli/rom.ld -f bin --hex -
# 10 80 00 00 00 00 00 00 00 00 00 00 00 00 00 00
# 78 56 34 12
```

Binary output starts at the lowest load address and fills gaps with
zeros. Intel HEX and S-records encode addresses in the records. Use
`-o -` to send the original bytes or records to standard output.

Hunk output selects m68k by default. Execution begins at offset zero
of the first hunk. The loader applies relocations between hunks.

```sh
printf '.text\nmoveq #0,%%d0\nrts\n' | rsasm -d gas --link -f hunk -o example -
```

For [flat images](usage.md#flat-images) on other architectures, omit
`--link` and use `--base` with `-f bin` or `-f ihex`.

In Rust, assemble with `Format::Elf` and select the final image with
`link::Options::with_image` and `output::LinkImage`. The builders
`with_script`, `with_gc_sections` and `with_output_name` set the layout,
section retention and image name.

## Build features

The `link` and [`compression`](debug.md#elf-debug-compression) features
both use qld, rsasm’s only direct dependency. Both are enabled by default
and can be selected independently. A build with `--no-default-features`
and only CPU features has no dependencies.

Cargo selects qld 0.2.1 on Linux hosts supported by its `oscall` dependency,
including fullrust, and on macOS and Windows. Other native hosts such as
s390x Linux use qld 0.1.1 to keep linking and compression available.
This choice follows the machine running rsasm, independently of the
architecture being assembled.

## APX references

For ordinary x86-64 ELF objects the assembler records prefix-specific GOT
and TLS relocation types. The linker needs these to retain the destination
register when rewriting an instruction. The built-in `--link` path uses
plain GOTPCREL for the APX GOT references that qld 0.2.1 can handle that
way. The linked-image test checks the destination and the address in
the resulting instruction.

qld 0.2.1 cannot process the APX TLS relocation types 44 and 45. Use an
external linker with APX support such as GNU ld 2.47 for these objects.
The public `link::link` entry point passes existing object bytes directly
to qld, so its supported input relocations depend on the qld version.
