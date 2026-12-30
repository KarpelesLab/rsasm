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

RSASM_ORACLES selects the binutils build as in tools/xas-diff. GAS and
OBJCOPY can also specify the individual tools.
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
]


def entries():
    for names, types, fields in GROUPS:
        for name in names.split():
            for ty in types.split() or [""]:
                key = name + ("." + ty if ty else "")
                yield key, tuple(fields.split())


def sample(field, which):
    if field == "Qnm":
        operand, v = sample("Qm", which)
        return operand, v | (v << 16)
    bank, shift, first, second = REG[field]
    n = second if which else first
    val = n >> 1 if field == "OddH" else n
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
    return "\n".join(lines + ["];",""])


def main(cmd):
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
    if len(sys.argv) != 2 or sys.argv[1] not in ("table", "check", "corpus"):
        sys.exit(__doc__)
    main(sys.argv[1])
