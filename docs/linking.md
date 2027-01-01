# Linking

[Documentation](README.md) · [Project overview](../README.md)

Use `--link` to produce an executable in the same process with
[qld](https://github.com/KarpelesLab/qld). This example runs on x86-64 Linux.

```console
$ rsasm -a x86-64 --link -o hello examples/hello.s
$ ./hello
Hello from rsasm!
```

Nothing is written between the two steps. The object exists only as bytes in
memory, and the image comes back the same way, which is why `--link` needs
neither a temporary file nor a second process. Whatever the link has to
report arrives through rsasm's own diagnostics, in the shape a refused
instruction has, and a link that fails exits non-zero instead of leaving
something unrunnable behind:

```console
$ rsasm --link -o bad bad.s
error: bad.o:(.text+0x1): undefined symbol: nowhere
rsasm: link failed: 1 error
```

A program that calls into a library needs the library and the loader that
will find it, which `-l`, `-L` and `--dynamic-linker` name exactly as they do
for GNU ld. `-l:<file>` names a file in the search path rather than a
`lib<name>`, which is how a C runtime's startup objects are reached:

```console
$ rsasm --link -o hi -L/usr/lib64 --dynamic-linker /lib64/ld-linux-x86-64.so.2 \
    -l:crt1.o -l:crti.o -lc -l:crtn.o hi.s
```

The libraries are searched after the assembled object, in the order they were
given. `-e` names the entry symbol, which is `_start` otherwise, and `-shared`
and `-pie` ask for a shared library or a position-independent executable in
place of the fixed-address static executable `--link` produces on its own.

qld links ELF and PE32+ images for x86-64 and AArch64, which is a small part
of what rsasm assembles, so a link it cannot do is refused before anything is
assembled rather than after:

```console
$ rsasm --link -a riscv64 -o never prog.s
rsasm: `--link` cannot make a program out of elf output for riscv64; qld links ELF and PE32+ objects for x86-64 and AArch64
```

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
