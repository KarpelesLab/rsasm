#!/usr/bin/env python3
"""Derive RISC-V scalar extension words from GNU as.

    tools/tables/riscv-scalar.py table
    tools/tables/riscv-scalar.py check
    tools/tables/riscv-scalar.py upstream

For every row, assemble independent register and immediate combinations
and check that subtracting the variable fields produces the same fixed
bits. Each extension spelling, the aliases and ordering suffixes are also
tested by upstream against the built rsasm. Use RSASM_ORACLES, GAS,
OBJCOPY and RSASM to specify non-default tool paths.
"""

import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
TABLE = ROOT / "src/arch/riscv/scalar_data.rs"
BIN = Path(os.getenv("RSASM_ORACLES", ROOT / "target/oracles")) / "bin"
GAS = os.getenv("GAS", BIN / "riscv64-elf-as")
COPY = os.getenv("OBJCOPY", BIN / "riscv64-elf-objcopy")
RSASM = os.getenv("RSASM", ROOT / "target/debug/rsasm")

# ISA, XLEN (zero for either), operand format, mnemonics
GROUPS = [
    ("Zba", 0, "R", "sh1add sh2add sh3add"),
    ("Zba", 64, "R", "add.uw sh1add.uw sh2add.uw sh3add.uw"),
    ("Zba", 64, "Unary", "zext.w"),
    ("Zba", 64, "Shift", "slli.uw"),
    ("Zbb", 0, "Unary", "clz ctz cpop sext.b sext.h orc.b"),
    ("Zbb", 64, "Unary", "clzw ctzw cpopw"),
    ("Zbb", 0, "R", "min minu max maxu"),
    ("Zbb|Zbkb", 0, "R", "andn orn xnor rol ror"),
    ("Zbb|Zbkb", 64, "R", "rolw rorw"),
    ("Zbb|Zbkb", 0, "Shift", "rori"),
    ("Zbb|Zbkb", 64, "ShiftW", "roriw"),
    ("Zbb|Zbkb", 32, "Unary", "zext.h rev8"),
    ("Zbb|Zbkb", 64, "Unary", "zext.h rev8"),
    ("Zbc|Zbkc", 0, "R", "clmul clmulh"),
    ("Zbc", 0, "R", "clmulr"),
    ("Zbs", 0, "R", "bclr bext binv bset"),
    ("Zbs", 0, "Shift", "bclri bexti binvi bseti"),
    ("Zbkb", 0, "Unary", "brev8"),
    ("Zbkb", 32, "Unary", "zip unzip"),
    ("Zbkb", 0, "R", "pack packh"),
    ("Zbkb", 64, "R", "packw"),
    ("Zbkx", 0, "R", "xperm4 xperm8"),
    ("Zicond", 0, "R", "czero.eqz czero.nez"),
    ("Zicbom", 0, "Cache", "cbo.clean cbo.flush cbo.inval"),
    ("Zicboz", 0, "Cache", "cbo.zero"),
    ("Zicbop", 0, "Prefetch", "prefetch.i prefetch.r prefetch.w"),
    ("Zihintpause", 0, "Nullary", "pause"),
    ("Zihintntl", 0, "Nullary", "ntl.p1 ntl.pall ntl.s1 ntl.all"),
    ("Zawrs", 0, "Nullary", "wrs.nto wrs.sto"),
    ("Zacas", 0, "Amo", "amocas.w amocas.d"),
    ("Zacas", 64, "Amo", "amocas.q"),
    ("Zabha&Zacas", 0, "Amo", "amocas.b amocas.h"),
]
for size in ("b", "h"):
    GROUPS.append(("Zabha", 0, "Amo", " ".join(
        f"amo{op}.{size}" for op in "add swap and or xor min max minu maxu".split())))
for size in ("b", "h", "w", "d"):
    bits = 64 if size == "d" else 0
    GROUPS.append(("Zalasr", bits, "AmoLoad", f"l{size}.aq l{size}.aqrl"))
    GROUPS.append(("Zalasr", bits, "AmoStore", f"s{size}.rl s{size}.aqrl"))


def examples(kind, bits):
    for d, a, b in ((2, 3, 4), (30, 31, 28), (8, 19, 10)):
        rd = d << 7
        rs1 = a << 15
        rs2 = b << 20
        shift = (0, 31 if kind == "ShiftW" else bits - 1, 17)[(2, 30, 8).index(d)]
        offset = (0, -2048, 2016)[(2, 30, 8).index(d)]
        yield {
            "Nullary": ("", 0),
            "R": (f"x{d},x{a},x{b}", rd | rs1 | rs2),
            "Unary": (f"x{d},x{a}", rd | rs1),
            "Shift": (f"x{d},x{a},{shift}", rd | rs1 | shift << 20),
            "ShiftW": (f"x{d},x{a},{shift}", rd | rs1 | shift << 20),
            "Cache": (f"(x{a})", rs1),
            "Prefetch": (f"{offset}(x{a})", rs1 | (offset & 4095) << 20),
            "Amo": (f"x{d},x{b},(x{a})", rd | rs1 | rs2),
            "AmoLoad": (f"x{d},(x{a})", rd | rs1),
            "AmoStore": (f"x{b},(x{a})", rs1 | rs2),
        }[kind]


def assemble(tool, bits, arch, lines):
    with tempfile.TemporaryDirectory() as temp:
        base = Path(temp)
        src, obj, raw = (base / f"input.{s}" for s in ("s", "o", "bin"))
        src.write_text("\n".join(lines) + "\n")
        args = [tool] if tool == GAS else [tool, "-a", f"riscv{bits}"]
        subprocess.run([*args, "-march=" + arch, "-o", obj, src], check=True)
        subprocess.run([COPY, "-O", "binary", "-j", ".text", obj, raw], check=True)
        return struct.unpack(f"<{len(lines)}I", raw.read_bytes())


def render(verify):
    words = {}
    checked = 0
    for bits in (32, 64):
        batches = {}
        for ext, width, kind, names in GROUPS:
            if width not in (0, bits):
                continue
            for name in names.split():
                key = name, width, kind, ext
                for isa in ext.split("|"):
                    arch = f"rv{bits}i_" + isa.lower().replace("&", "_")
                    batch = batches.setdefault(arch, [])
                    for args, fields in examples(kind, bits):
                        batch.append((key, f"{name} {args}".rstrip(), fields))
                        if verify and kind == "Amo":
                            for suffix, ordering in (("aq", 2), ("rl", 1), ("aqrl", 3)):
                                batch.append((key, f"{name}.{suffix} {args}", fields | ordering << 25))
                        if verify and kind in ("Shift", "ShiftW") and name != "slli.uw":
                            alias = name.replace("i", "") if name.startswith("ror") else name[:-1]
                            batch.append((key, f"{alias} {args}", fields))
        for arch, batch in batches.items():
            lines = [row[1] for row in batch]
            refs = assemble(GAS, bits, arch, lines)
            if verify:
                got = assemble(RSASM, bits, arch, lines)
                for line, actual, wanted in zip(lines, got, refs):
                    if actual != wanted:
                        sys.exit(f"{arch} {line}: got {actual:08x}, expected {wanted:08x}")
            for (key, line, fields), word in zip(batch, refs):
                base = word ^ fields
                assert base & fields == 0 and words.setdefault(key, base) == base, (arch, line, hex(word))
                checked += 1
    print(f"{len(words)} scalar forms, {checked} GNU as encodings")
    out = ["// Generated by tools/tables/riscv-scalar.py from GNU as 2.47.\n\n",
           "use super::*;\n\n#[rustfmt::skip]\npub(super) static SCALAR: &[Def] = &[\n"]
    for (name, width, kind, ext), base in words.items():
        flags = [f"RV{width}"] if width else []
        if "|" in ext:
            ext, other = ext.split("|")
            flags.append("OR_" + other.upper())
        if "&" in ext:
            ext, other = ext.split("&")
            flags.append("AND_" + other.upper())
        flag = " | ".join(flags) or "0"
        out.append(f'    ext("{name}", {kind}, 0x{base >> 16:04x}_{base & 0xffff:04x}, Ext::{ext}, {flag}),\n')
    out.append("];\n")
    return "".join(out)


if __name__ == "__main__":
    if sys.argv[1:] not in (["check"], ["table"], ["upstream"]):
        sys.exit(__doc__)
    result = render(sys.argv[1] == "upstream")
    if sys.argv[1] == "table":
        TABLE.write_text(result)
    elif result != TABLE.read_text():
        sys.exit(f"{TABLE} needs regenerating")
