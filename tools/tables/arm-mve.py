#!/usr/bin/env python3
"""Regenerate the ARMv8.1-M MVE register and immediate forms.

The operand fields below follow the Armv8.1-M encoding diagrams. Obtain the
fixed bits of each typed instruction by assembling two independent sets of
operands with GNU as, checking that inserting the fields reproduces each
word. The register sets exercise both ends of the MVE register bank, the
odd and even register constraints on reductions and the reversed sources
on register shifts. No assembler is needed at build time.

    tools/tables/arm-mve.py table    # write src/arch/arm/mve/table.rs
    tools/tables/arm-mve.py check    # fail if the table is stale
    tools/tables/arm-mve.py corpus   # print both examples of every form
    tools/tables/arm-mve.py upstream # compare positive GNU tests with rsasm

RSASM_ORACLES selects the binutils build as in tools/xas-diff. GAS and
OBJCOPY can also specify the individual tools. For upstream, first build
the rsasm binary with ARM enabled. RSASM and BINUTILS can specify the
executable and unpacked source directory explicitly.
"""

import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
TABLE = ROOT / "src/arch/arm/mve/table.rs"
BIN = Path(os.environ.get("RSASM_ORACLES", ROOT / "target/oracles")) / "bin"
GAS = os.environ.get("GAS", BIN / "arm-none-eabi-as")
OBJCOPY = os.environ.get("OBJCOPY", BIN / "arm-none-eabi-objcopy")
HEADER = ".syntax unified\n.thumb\n.arch armv8.1-m.main\n.arch_extension mve.fp\n"

# Core and Q register locations in manual word order. Q registers use
# three bits. The remaining bits in the corresponding D slot are fixed.
REG = {
    "Qd": ("q", 13, 1, 7), "Qn": ("q", 17, 2, 5), "Qm": ("q", 1, 3, 6),
    "Rd": ("r", 12, 4, 11), "Rn": ("r", 16, 2, 14), "Rm": ("r", 0, 4, 12),
    "EvenD": ("r", 12, 4, 14), "OddH": ("r", 20, 7, 11),
    "EvenN": ("r", 16, 4, 14), "OddM": ("r", 0, 7, 11),
}

I = "i8 i16 i32"
S = "s8 s16 s32"
U = "u8 u16 u32"
SU = S + " " + U
F = "f16 f32"
SIZES = "8 16 32"
LONG = "s16 s32 u16 u32"
TO_INT = "s16.f16 s32.f32 u16.f16 u32.f32"
CVT = TO_INT + " f16.s16 f32.s32 f16.u16 f32.u32"

# Mnemonics, element types, operand fields. The type on a bitwise
# operation is optional and has no effect on its instruction word.
GROUPS = [
    ("vpnot", "", ""),
    ("vctp", "8 16 32 64", "Rn"),
    ("vbic vand veor vorr vorn vpsel", "", "Qd Qn Qm"),
    ("vmov", "", "Qd Qnm"),
    ("vmvn", "", "Qd Qm"),
    ("vadd vsub vmul", I, "Qd Qn Qm"),
    ("vadd vsub vmul vmla vmlas", I, "Qd Qn Rm"),
    ("vadc vadci vsbc vsbci", "i32", "Qd Qn Qm"),
    ("vabd vhadd vhsub vrhadd vmax vmin vmulh vrmulh vqadd vqsub", SU, "Qd Qn Qm"),
    ("vhadd vhsub vqadd vqsub", SU, "Qd Qn Rm"),
    ("vmullb vmullt", SU + " p8 p16", "Qd Qn Qm"),
    ("vqdmullb vqdmullt", "s16 s32", "Qd Qn Qm"),
    ("vqdmullb vqdmullt", "s16 s32", "Qd Qn Rm"),
    ("vqdmladh vqdmladhx vqrdmladh vqrdmladhx vqdmlsdh vqdmlsdhx "
     "vqrdmlsdh vqrdmlsdhx vqdmulh vqrdmulh", S, "Qd Qn Qm"),
    ("vqdmlah vqrdmlah vqdmlash vqrdmlash vqdmulh vqrdmulh", S, "Qd Qn Rm"),
    ("vabs vneg vcls vmaxa vmina vqabs vqneg", S, "Qd Qm"),
    ("vclz", I, "Qd Qm"),
    ("vmovlb vmovlt", "s8 s16 u8 u16", "Qd Qm"),
    ("vmovnb vmovnt", "i16 i32", "Qd Qm"),
    ("vqmovnb vqmovnt", LONG, "Qd Qm"),
    ("vqmovunb vqmovunt", "s16 s32", "Qd Qm"),
    ("vrev16", "8", "Qd Qm"),
    ("vrev32", "8 16", "Qd Qm"),
    ("vrev64", SIZES, "Qd Qm"),
    ("vbrsr", SIZES, "Qd Qn Rm"),
    ("vdup", SIZES, "Qn Rd"),
    ("vshl vqshl vrshl vqrshl", SU, "Qd Qm Qn"),
    ("vshl vqshl vrshl vqrshl", SU, "Qd Rm"),
    ("vddup vidup", U, "Qd EvenN Stride"),
    ("vdwdup viwdup", U, "Qd EvenN OddM Stride"),
    ("vcadd", I, "Qd Qn Qm RotateAdd"),
    ("vhcadd", S, "Qd Qn Qm RotateAdd"),
    ("vshl", I, "Qd Qm Left(N)"),
    ("vqshl", SU, "Qd Qm Left(N)"),
    ("vqshlu", S, "Qd Qm Left(N)"),
    ("vrshr vshr", SU, "Qd Qm Right(N)"),
    ("vsli", SIZES, "Qd Qm Left(N)"),
    ("vsri", SIZES, "Qd Qm Right(N)"),
    ("vshlc", "", "Qd Rm Carry"),
    ("vshllb vshllt", "s8 s16 u8 u16", "Qd Qm Widen(N)"),
    ("vshllb vshllt", "s8 s16 u8 u16", "Qd Qm Full(N)"),
    ("vqrshrnb vqrshrnt vqshrnb vqshrnt", LONG, "Qd Qm Narrow(N)"),
    ("vqrshrunb vqrshrunt vqshrunb vqshrunt", "s16 s32", "Qd Qm Narrow(N)"),
    ("vshrnb vshrnt vrshrnb vrshrnt", "i16 i32", "Qd Qm Narrow(N)"),
    # Reductions use either a single core destination or two independently
    # selected registers. An odd high register need not follow the low one.
    ("vmaxv vminv", SU, "Rd Qm"),
    ("vmaxav vminav", S, "Rd Qm"),
    ("vaddv vaddva", SU, "EvenD Qm"),
    ("vaddlv vaddlva", "s32 u32", "EvenD OddH Qm"),
    ("vabav", SU, "Rd Qn Qm"),
    ("vmlav vmlava vmladav vmladava", SU, "EvenD Qn Qm"),
    ("vmladavx vmladavax vmlsdav vmlsdava vmlsdavx vmlsdavax", S, "EvenD Qn Qm"),
    ("vmlaldav vmlaldava vmlalv vmlalva", LONG, "EvenD OddH Qn Qm"),
    ("vmlaldavx vmlaldavax vmlsldav vmlsldava vmlsldavx vmlsldavax",
     "s16 s32", "EvenD OddH Qn Qm"),
    ("vrmlaldavh vrmlaldavha vrmlalvh vrmlalvha", "s32 u32", "EvenD OddH Qn Qm"),
    ("vrmlaldavhx vrmlaldavhax vrmlsldavh vrmlsldavha vrmlsldavhx vrmlsldavhax",
     "s32", "EvenD OddH Qn Qm"),
    # Floating-point vector and vector-by-scalar arithmetic.
    ("vadd vsub vmul vabd vfma vfms vmaxnm vminnm", F, "Qd Qn Qm"),
    ("vadd vsub vmul vfma vfmas", F, "Qd Qn Rm"),
    ("vabs vneg vmaxnma vminnma vrinta vrintm vrintn vrintp vrintx vrintz", F, "Qd Qm"),
    ("vmaxnmv vmaxnmav vminnmv vminnmav", F, "Rd Qm"),
    ("vcadd", F, "Qd Qn Qm RotateAddFp"),
    ("vcmul", F, "Qd Qn Qm RotateMul"),
    ("vcmla", F, "Qd Qn Qm RotateMla"),
    ("vcvt", CVT, "Qd Qm"),
    ("vcvt", CVT, "Qd Qm Fraction(N)"),
    ("vcvta vcvtm vcvtn vcvtp", TO_INT, "Qd Qm"),
    ("vcvtb vcvtt", "f16.f32 f32.f16", "Qd Qm"),
]


def entries():
    for names, types, fields in GROUPS:
        for name in names.split():
            for ty in types.split() or [""]:
                key = name + ("." + ty if ty else "")
                width = ty.split(".")[0].lstrip("isuf")
                yield key, tuple(fields.replace("(N)", f"({width})").split())


def sample(field, which):
    if field == "Qnm":
        operand, v = sample("Qm", which)
        return operand, v | (v << 16)
    if "(" in field:
        name, n = field[:-1].split("(")
        size = int(n)
        if name == "Full":
            # The largest widening shift has a distinct encoding.
            return f"#{size}", 0
        limit = size // 2 if name == "Narrow" else size
        amount = limit - int(name in ("Left", "Widen")) if which else 1
        bits = {"Left": size + amount, "Right": 2 * size - amount,
                "Narrow": size - amount, "Widen": size + amount,
                "Fraction": 64 - amount}[name]
        return f"#{amount}", bits << 16
    if field == "Carry":
        return ("#32", 0) if which else ("#31", 31 << 16)
    if field == "Stride":
        return ("#8", 0x81) if which else ("#1", 0)
    if field.startswith("Rotate"):
        if which:
            return "#270", {"RotateAdd": 1 << 12, "RotateAddFp": 1 << 24,
                            "RotateMul": 0x1001, "RotateMla": 3 << 23}[field]
        return ("#90" if field.startswith("RotateAdd") else "#0"), 0
    bank, shift, first, second = REG[field]
    n = second if which else first
    val = n >> 1 if field == "OddH" else n & ~1 if field == "OddM" else n
    return bank + str(n), val << shift


def examples(forms):
    for name, fields in forms:
        for which in (0, 1):
            args = [sample(f, which) for f in fields]
            source = (name + " " + ", ".join(s for s, _ in args)).strip()
            yield source, sum(bits for _, bits in args)


def assemble(rows):
    with tempfile.TemporaryDirectory() as d:
        source, obj, raw = [Path(d) / name for name in ("in.s", "out.o", "out.bin")]
        source.write_text(HEADER + "".join(s + "\n" for s, _ in rows))
        subprocess.run([GAS, "-o", obj, source], check=True)
        subprocess.run([OBJCOPY, "-O", "binary", "-j", ".text", obj, raw], check=True)
        words = [(hi << 16) | lo for hi, lo in struct.iter_unpack("<HH", raw.read_bytes())]
    assert len(words) == len(rows)
    return words


def render(forms, rows):
    words = assemble(rows)
    lines = [
        "//! MVE forms in mnemonic order. Generated by `tools/tables/arm-mve.py table`.",
        "",
        "use super::{Field::*, Form};",
        "",
        "#[rustfmt::skip]",
        "pub(super) static FORMS: &[Form] = &[",
    ]
    for i, (name, fields) in enumerate(forms):
        base = words[2 * i] ^ rows[2 * i][1]
        for j in (2 * i, 2 * i + 1):
            source, bits = rows[j]
            if base & bits or (base | bits) != words[j]:
                sys.exit(f"{source} encoded as {words[j]:08x}, fields gave {base:08x} | {bits:08x}")
        lines.append(f'    Form("{name}", 0x{base:08x}, &[{", ".join(fields)}]),')
    return "\n".join(lines + ["];", ""])


def upstream():
    """Run the GNU tests directly from their source tree without copying fixtures."""
    tree = Path(os.environ.get("BINUTILS", BIN.parent / "src/binutils-2.47"))
    tests = tree / "gas/testsuite/gas/arm"
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    rsasm = os.environ.get("RSASM", target / "debug/rsasm")
    cases = [p for p in sorted(tests.glob("mve-*.s"))
             if "-bad" not in p.stem and "-err" not in p.stem]
    if not cases:
        sys.exit(f"no MVE cases in {tests}, set BINUTILS to the binutils source tree")
    total = 0
    with tempfile.TemporaryDirectory() as d:
        src, obj, raw = [Path(d) / name for name in ("in.s", "out.o", "out.bin")]

        def text(args):
            subprocess.run([*args, "-o", obj, src], check=True)
            subprocess.run([OBJCOPY, "-O", "binary", "-j", ".text", obj, raw], check=True)
            return raw.read_bytes()

        for case in cases:
            # A few tests mix scalar .f64 instructions with vector operations.
            src.write_text(HEADER + ".arch_extension fp.dp\n" + case.read_text())
            try:
                expected = text([GAS])
                actual = text([rsasm, "-a", "thumb"])
            except subprocess.CalledProcessError:
                sys.exit(f"assembly failed for {case.name}")
            if actual != expected:
                at = next((i for i, (x, y) in enumerate(zip(actual, expected)) if x != y),
                          min(len(actual), len(expected)))
                sys.exit(f"{case.name} differs at .text+0x{at:x}")
            total += len(expected)
    print(f"{len(cases)} MVE tests, {total:,} bytes match GNU as")


def main(cmd):
    if cmd == "upstream":
        return upstream()
    forms = sorted(entries())
    rows = list(examples(forms))
    if cmd == "corpus":
        print(HEADER, end="")
        print("\n".join(s for s, _ in rows))
        return
    result = render(forms, rows)
    if cmd == "table":
        TABLE.write_text(result)
    elif result != TABLE.read_text():
        sys.exit(f"out of date: {TABLE}")
    print(f"{len(forms)} MVE forms, {len(rows)} GNU as examples")


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1] not in ("table", "check", "corpus", "upstream"):
        sys.exit(__doc__)
    main(sys.argv[1])
