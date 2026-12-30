"""Check ELF PIC expressions against linked addresses, independent of NASM."""

import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory


def check(rsasm, tools, bits, directory):
    def run(*argv):
        return subprocess.check_output(argv, cwd=directory, text=True)

    def tool(name):
        return tools / ("x86_64-elf-" + name)

    def assemble(unit, source):
        (directory / (unit + ".asm")).write_text(source)
        run(rsasm, "-a", arch, "-f", f"elf{bits}", "-d", "nasm", "-o",
            unit + ".o", unit + ".asm")

    if bits == 32:
        arch, emulation = "i386", "elf_i386"
        instructions = """
            call .here
        .here:
            pop ebx
            add ebx, _GLOBAL_OFFSET_TABLE_ + $$ - .here wrt ..gotpc
            mov eax, [ebx + item wrt ..gotoff]
            mov eax, [tid wrt ..tlsie]
        """
    else:
        arch, emulation = "x86-64", "elf_x86_64"
        instructions = """
            lea rdi, [rel _GLOBAL_OFFSET_TABLE_ wrt ..gotpc]
            dq item wrt ..gotoff
            mov rax, [rel tid wrt ..gottpoff]
        """

    assemble("provider", "section .tdata\nglobal tid\ntid: dd 17\n")
    assemble("client", f"""
        bits {bits}
        global _start
        extern tid, _GLOBAL_OFFSET_TABLE_
        section .text
    _start:
        nop
        dd _GLOBAL_OFFSET_TABLE_ wrt ..gotpc
        {instructions}
        section .data
        dd 3
    item: dd 4
    """)
    run(tool("ld"), "-m", emulation, "-o", "program", "client.o", "provider.o")
    run(tool("objcopy"), "-O", "binary", "-j", ".text", "program", "text.bin")
    code = (directory / "text.bin").read_bytes()
    symbols = {name: int(addr, 16) for addr, _, name in
               (line.split() for line in run(tool("nm"), "program").splitlines())}
    start, got = symbols["_start"], symbols["_GLOBAL_OFFSET_TABLE_"]

    def field(offset, width=4):
        return int.from_bytes(code[offset:offset + width], "little", signed=True)

    def verify(label, actual, expected):
        if actual != expected:
            raise ValueError(f"ELF{bits} {label} expected {expected!r}, got {actual!r}")

    # Verify the psABI values using final addresses. The static link relaxes
    # the initial-exec TLS load to an immediate offset from the thread pointer.
    verify("GOT data expression", start + field(1), got)
    if bits == 32:
        verify("GOT base", symbols["_start.here"] + field(13), got)
        verify("local data address", got + field(19), symbols["item"])
        verify("relaxed TLS load", code[23:], bytes.fromhex("b8 fc ff ff ff"))
    else:
        verify("GOT base", start + 12 + field(8), got)
        verify("local data address", got + field(12, 8), symbols["item"])
        verify("relaxed TLS load", code[20:], bytes.fromhex("48 c7 c0 fc ff ff ff"))
    print(f"[elf{bits}] linked GOT base, local data offset and TLS access verified")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        for size in (32, 64):
            check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), size, Path(tmp))
