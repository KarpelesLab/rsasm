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
import re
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
    ("H", 0, "TranslationFence", "hfence.vvma hfence.gvma"),
    ("H", 0, "GuestLoad", "hlv.b hlv.bu hlv.h hlv.hu hlv.w hlvx.hu hlvx.wu"),
    ("H", 64, "GuestLoad", "hlv.wu hlv.d"),
    ("H", 0, "GuestStore", "hsv.b hsv.h hsv.w"),
    ("H", 64, "GuestStore", "hsv.d"),
    ("Svinval", 0, "Invalidate", "sinval.vma hinval.vvma hinval.gvma"),
    ("Svinval", 0, "Nullary", "sfence.w.inval sfence.inval.ir"),
    ("Smrnmi", 0, "Nullary", "mnret"),
    ("Smctr|Ssctr", 0, "Nullary", "sctrclr"),
    ("Zicfilp", 0, "LandingPad", "lpad"),
    ("Zicfiss", 0, "ShadowPush", "sspush"),
    ("Zicfiss", 0, "ShadowPop", "sspopchk"),
    ("Zicfiss", 0, "Rd", "ssrdp"),
    ("Zicfiss", 0, "Amo", "ssamoswap.w"),
    ("Zicfiss", 64, "Amo", "ssamoswap.d"),
    ("Zimop", 0, "Unary", " ".join(f"mop.r.{i}" for i in range(32))),
    ("Zimop", 0, "R", " ".join(f"mop.rr.{i}" for i in range(8))),
    ("Zknd", 32, "ByteSelect", "aes32dsi aes32dsmi"),
    ("Zkne", 32, "ByteSelect", "aes32esi aes32esmi"),
    ("Zknd", 64, "R", "aes64ds aes64dsm"),
    ("Zkne", 64, "R", "aes64es aes64esm"),
    ("Zknd", 64, "Unary", "aes64im"),
    ("Zknd|Zkne", 64, "RoundNumber", "aes64ks1i"),
    ("Zknd|Zkne", 64, "R", "aes64ks2"),
    ("Zknh", 0, "Unary", "sha256sig0 sha256sig1 sha256sum0 sha256sum1"),
    ("Zknh", 32, "R", "sha512sig0h sha512sig0l sha512sig1h sha512sig1l sha512sum0r sha512sum1r"),
    ("Zknh", 64, "Unary", "sha512sig0 sha512sig1 sha512sum0 sha512sum1"),
    ("Zksed", 0, "ByteSelect", "sm4ed sm4ks"),
    ("Zksh", 0, "Unary", "sm3p0 sm3p1"),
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
        i = (2, 30, 8).index(d)
        shift = (0, 31 if kind == "ShiftW" else bits - 1, 17)[i]
        offset = (0, -2048, 2016)[i]
        byte = (0, 3, 1)[i]
        round_number = (0, 10, 7)[i]
        label = (0, 1048575, 0x23456)[i]
        link = (1, 5, 1)[i]
        yield {
            "Nullary": ("", 0),
            "TranslationFence": [("", 0), (f"x{a}", rs1), (f"x{a},x{b}", rs1 | rs2)][i],
            "Invalidate": (f"x{a},x{b}", rs1 | rs2),
            "GuestLoad": (f"x{d},(x{a})", rd | rs1),
            "GuestStore": (f"x{b},(x{a})", rs1 | rs2),
            "Rd": (f"x{d}", rd),
            "ShadowPush": (f"x{link}", link << 20),
            "ShadowPop": (f"x{link}", link << 15),
            "LandingPad": (str(label), label << 12),
            "ByteSelect": (f"x{d},x{a},x{b},{byte}", rd | rs1 | rs2 | byte << 30),
            "RoundNumber": (f"x{d},x{a},{round_number}", rd | rs1 | round_number << 20),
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


def text_bytes(tool, bits, arch, source):
    with tempfile.TemporaryDirectory() as temp:
        base = Path(temp)
        src, obj, raw = (base / f"input.{s}" for s in ("s", "o", "bin"))
        src.write_text(source)
        args = [tool] if tool == GAS else [tool, "-a", f"riscv{bits}"]
        subprocess.run([*args, "-march=" + arch, "-o", obj, src], check=True)
        subprocess.run([COPY, "-O", "binary", "-j", ".text", obj, raw], check=True)
        return raw.read_bytes()


def assemble(tool, bits, arch, lines):
    raw = text_bytes(tool, bits, arch, "\n".join(lines) + "\n")
    return struct.unpack(f"<{len(lines)}I", raw)


def suites():
    tests = Path(os.environ["BINUTILS"]) / "gas/testsuite/gas/riscv"
    count = size = 0
    for pattern in ("h-ext-*.d", "smctr-ssctr.d", "smrnmi.d", "svinval.d",
                    "zicfisslp-*.d", "zimop.d", "zk*.d", "insn.d"):
        for test in sorted(tests.glob(pattern)):
            options = test.read_text()
            if "#error_output" in options:
                continue
            arch = re.search(r"#as:.*-march=(\S+)", options)[1]
            name = re.search(r"^#source:\s*(\S+)", options, re.M)
            source = (tests / name[1] if name else test.with_suffix(".s")).read_text()
            if test.name == "insn.d":
                # Compare the resolved local displacements. Under relaxation
                # LLVM leaves zeros where GNU writes provisional offsets.
                source = ".option norelax\n" + source
            ref = text_bytes(GAS, arch[2:4], arch, source)
            actual = text_bytes(RSASM, arch[2:4], arch, source)
            if actual != ref:
                sys.exit(f"{test.name} {arch} differs from GNU as")
            count += 1
            size += len(ref)
    assert count >= 19
    print(f"{count} GNU scalar tests, {size} .text bytes")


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
        flag = f"RV{width}" if width else "0"
        pair = re.split(r"[|&]", ext)
        row = f'ext("{name}", {kind}, 0x{base >> 16:04x}_{base & 0xffff:04x}, Ext::{pair[0]}, {flag})'
        if len(pair) > 1:
            join = "either" if "|" in ext else "both"
            row = f"{join}({row}, Ext::{pair[1]})"
        out.append(f"    {row},\n")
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
    if sys.argv[1] == "upstream" and "BINUTILS" in os.environ:
        suites()
