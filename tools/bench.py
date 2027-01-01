#!/usr/bin/env python3
"""Compare two rsasm builds on identical input. Requires a POSIX host with wait4."""

import argparse
import filecmp
import os
from pathlib import Path
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import time


def cases(n):
    """Keep the same instruction mix at different scales."""
    yield "x86", "-a x86-64 -f bin", "addq $17,%rax\nxor %ecx,%ecx\nmovq 8(%rcx,%rdx,4),%r9\n" * n
    yield "labels", "-a x86-64 -f elf", "".join(
        f"lbl{i}: leaq lbl{i}(%rip),%rdi\ncall ext{i}\n.quad lbl{i}\n" for i in range(n)
    )
    # Each reference names a distinct section. Keep the number of section
    # and relocation headers within the range of older ELF writers.
    yield "sections", "-a x86-64 -f elf", "".join(
        f'.section .data.item{i},"aw"\n.quad .data.item{i}\n' for i in range(min(n, 32000))
    )
    for fmt in ("coff", "macho"):
        yield fmt, f"-a x86-64 -f {fmt}", "".join(
            f"_function_{i}: .quad _external_{i}\n.quad _function_{i}\n" for i in range(n)
        )
        yield fmt + "data", f"-a x86-64 -f {fmt}", f".data\n.space {n * 1024},90\n"
    yield "comdat", "-a x86-64 -f coff", "".join(
        f'.section .text$fn{i},"xr",discard,fn{i}\n.globl fn{i}\nfn{i}: .quad ext{i}\n'
        for i in range(max(1, n // 4))
    )
    yield "arm", "-a arm -f bin", "mov r0,#42\nadd r1,r0,r2\nstr r1,[r3,#8]\n" * n
    yield "aarch64", "-a aarch64 -f bin", "mov x0,#42\nadd x1,x0,x2\nstr x1,[x3,#8]\n" * n
    yield "sve", "-a aarch64 -f bin", "ptrue p0.s\nld1w {z0.s},p0/z,[x0]\nfmla z1.s,p0/m,z0.s,z2.s\n" * n
    yield "riscv", "-a riscv64 -f bin", "li a0,42\nadd a1,a0,a2\nsd a1,8(a3)\n" * n
    yield "powerpc", "-a powerpc -f bin", "li 3,12\naddi 4,3,1\nstw 4,8(1)\n" * n
    yield "sparc", "-a sparcv9 -f bin", (
        "add %g1,%g2,%l0\nldx [%o6+32],%i1\nstx %o1,[%o2+%o4]\n"
        "subcc %i1,1,%i1\nxor %g1,%g2,%o0\n" * n
    )
    yield "sparc-relocs", "-a sparcv9 -f elf", (
        "sethi %hi(addr+4),%o0\nor %o0,%lo(addr+4),%o0\ncall helper\nnop\n" * n
    )
    yield "m68k", "-a 68020 -f bin", " move.l (a0)+,d1\n add.l d1,d2\n move.w d0,8(a2,d3.w)\n" * n
    yield "m68k-bcc", "-a 68020 -f bin", "".join(
        f"lbl{i}: cmpi.l #17,d1\n beq dst{i}\n bne lbl{i}\ndst{i}: dbra d1,lbl{i}\n" for i in range(n)
    )
    yield "68080", "-a 68080 -f bin", " move.l d1,e3\n load.q (a0)+,e0\n paddb e0,e5,e4\n fadd.x e0,e7,e8\n" * n
    yield "coldfire", "-a cfv4e -f bin", " move.l (a0)+,d1\n mac.w d1.u,d2.l,acc3\n move.l accext01,d2\n" * n
    yield "6502", "-a 6502 -f bin", " lda #$23\n adc $40,x\n sta $1234\n" * n
    yield "z80", "-a z80 -f bin", " ld a,(ix+5)\n ld hl,1234h\n add a,b\n" * n
    yield "data", "-a x86-64 -f bin", ".long 1,2,3,4,5,6,7,8\n" * n
    yield "signed", "-a x86-64 -f elf", ".data\n" + ".long -1,-2,-3,-4,-5,-6,-7,-8\n" * n
    yield "macro", "-a x86-64 -f elf", (
        ".macro emit x, y, z=4, a=5, b=6, c=7, d=8, e=9\n"
        ".long \\x,\\y,\\z,\\a,\\b,\\c,\\d,\\e\n.endm\n" + "emit 1,2\n" * n
    )
    yield "repeat", "-a i386 -d nasm -f bin", f"times {n * 256} db 1,2,3,4\n"
    yield "times", "-a i386 -d nasm -f bin", f"times {n} mov eax, addr1\naddr1: ret\n"
    yield "pattern", "-a x86-64 -f bin", f".byte 0xff\n.fill {n * 341},3,0x123456\n"
    yield "fill", "-a x86-64 -f bin", f".space {n * 2048},90\n"
    # A large HEX workload crosses 64 KiB and needs a wider code address.
    yield "ihex", "-a arm -f ihex", f".space {n * 128},90\n"
    yield "hex", "-a x86-64 -f bin --hex", f".space {n * 64},90\n"


def measure(binary, args, source, output):
    cmd = [binary, *shlex.split(args), source]
    to_stdout = "--hex" in args
    if not to_stdout:
        cmd += ["-o", output]
    with open(output if to_stdout else os.devnull, "wb") as out:
        start = time.perf_counter()
        with subprocess.Popen(cmd, stdout=out) as proc:
            _, status, usage = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(status)
            if proc.returncode:
                raise subprocess.CalledProcessError(proc.returncode, cmd)
        duration = time.perf_counter() - start
    rss = usage.ru_maxrss / (1024 * 1024 if sys.platform == "darwin" else 1024)
    return duration * 1000, (usage.ru_utime + usage.ru_stime) * 1000, rss


def canonical_coff(path):
    """Compare COFF tables independently of symbol and string table order."""
    script = Path(__file__).resolve().parent / "coff-diff" / "canon.sh"
    records = subprocess.check_output(["bash", "-eo", "pipefail", script, path])
    if not all(key in records for key in (b"machine ", b"\nsection ", b"\nsymbol ", b"\nreloc ")):
        sys.exit(f"{path}: incomplete COFF comparison")
    return records


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--runs", type=int, default=7)
    parser.add_argument("--size", type=int, default=20000)
    workloads = parser.add_mutually_exclusive_group()
    workloads.add_argument("--case", action="append", choices=[c[0] for c in cases(1)])
    workloads.add_argument("--input", type=Path, help="benchmark an existing assembly source")
    parser.add_argument("--flags", help="assembler flags for --input (default: --64)")
    parser.add_argument("--canonical-coff", action="store_true",
                        help="allow reordered COFF tables in coff and comdat (requires llvm-readobj)")
    args = parser.parse_args()
    if args.runs <= 0 or args.size <= 0:
        parser.error("size and runs must be positive")
    if args.flags and args.input is None:
        parser.error("--flags requires --input")
    inputs = [("input", args.flags or "--64", None)] if args.input else cases(args.size)
    binaries = args.before.resolve(), args.after.resolve()
    print("case        wall ms (old/new)     CPU ms (old/new)     peak MiB (old/new)")
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        source = args.input.resolve() if args.input else root / "case.s"
        outputs = root / "before", root / "after"
        for case, flags, code in inputs:
            if args.case and case not in args.case:
                continue
            if code is not None:
                source.write_text(code)
            samples = [], []
            reference = None
            for run in range(args.runs + 1):
                # Warm up each build once. Alternate which build runs first.
                for i in (0, 1) if run % 2 == 0 else (1, 0):
                    result = measure(binaries[i], flags, source, outputs[i])
                    if run:
                        samples[i].append(result)
                filecmp.clear_cache()
                if reference:
                    if not all(filecmp.cmp(a, b, shallow=False) for a, b in zip(reference, outputs)):
                        sys.exit(f"{case}: output changed after warm-up")
                elif not run and args.canonical_coff and case in ("coff", "comdat"):
                    if canonical_coff(outputs[0]) != canonical_coff(outputs[1]):
                        sys.exit(f"{case}: different COFF records")
                    # Inspect each object once, outside the measurements. Verify
                    # every later output against its own checked warm-up image.
                    reference = [shutil.copyfile(p, p.with_suffix(".obj")) for p in outputs]
                elif not outputs[0].stat().st_size or not filecmp.cmp(*outputs, shallow=False):
                    sys.exit(f"{case}: empty or different output")
            medians = [list(map(statistics.median, zip(*runs))) for runs in samples]
            columns = [f"{a:8.1f} / {b:7.1f}" for a, b in zip(*medians)]
            print(f"{case:<9} " + "   ".join(columns), flush=True)


if __name__ == "__main__":
    main()
