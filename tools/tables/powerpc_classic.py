#!/usr/bin/env python3
"""Derive 32-bit POWER and PowerPC profile masks and forms from binutils 2.47.

Run tools/tables/powerpc_classic.py table or check after tools/oracles/build.sh.
The opcode and operand expressions share powerpc.py's parser. The flags of
each CPU come from the disassembler's CPU table, with the same include and
exclude tests used to decide whether an opcode belongs to a dialect.
"""
from collections import defaultdict
import os
import re
import sys

import powerpc as p

OUTPUT = os.path.join(p.ROOT, "src", "arch", "powerpc", "classic_table.rs")
MODELS = ["pwr", "pwr2", "403", "405", "440", "601", "603", "620", "7400",
          "7450", "750cl", "860", "booke", "e300", "e500", "e500mc", "750"]

FIELDS = dict(p.FIELD, RD="Rt", RSO="Rt", RTO="Rt", RAOPT="Ra", RBOPT="Rb",
              RAX="Ra", RBX="Rb", RAB="RaRb", CR="CrfBi", CRFD="CrfD", CRFS="CrfLo",
              BTF="CrbD", SI="Simm", SISIGNOPT="SimmU", UI="Uimm", UISIGNOPT="SimmU",
              SPR="Spr", PMR="Spr", SPRBAT="SprBat", SPRG="SprG",
              NB="ByteCount", NBI="ByteCount", TO="To", BD="Rel14", BDA="Abs14",
              MBE="Mb5", ME="Me5", SH="Sh5", SHO="Sh5", FXM="Crm",
              SLWn="RotN(Slwi)", SRWn="RotN(Srwi)", WC="Uim(2, 21)",
              L2OPT="Uim(2, 21)", LS="Uim(2, 21)")
MEMORY = {"D": "MemD", "EVUIMM_2": "MemSpe(2)", "EVUIMM_4": "MemSpe(4)",
          "EVUIMM_8": "MemSpe(8)", "PSD": "MemPs"}


def cpus():
    hdr = open(os.path.join(p.BINUTILS, "include/opcode/ppc.h")).read()
    dis = open(os.path.join(p.BINUTILS, "opcodes/ppc-dis.c")).read()
    bits = {k: int(v, 16) for k, v in
            re.findall(r"#define\s+(PPC_OPCODE_\w+)\s+(0x[\da-fA-F]+)", hdr)}
    out = []
    for model in MODELS:
        if model == "750":
            # A G3 has the 750 SPRs without the 750CL paired-single unit.
            out.append(bits["PPC_OPCODE_PPC"] | bits["PPC_OPCODE_750"])
        else:
            flags = re.search(r'\{ "' + model + r'",([^,]*),', dis).group(1)
            out.append(sum(bits[k] for k in set(re.findall(r"PPC_OPCODE_\w+", flags))))
    return out


def existing():
    names = set()
    for path in [p.BASE, p.TABLE]:
        for name, flags in re.findall(r'\bd\("([^"]+)",.*?\],\s*([^)]*)\)', open(path).read()):
            names.add(name)
            if "RC" in flags:
                names.add(name + ".")
            if "OE" in flags:
                names.update([name + "o", name + "o."])
    return names


def translate(operands, fields):
    out = []
    it = iter(fields)
    for name in it:
        if name in MEMORY:
            assert next(it) in ("RA", "RA0")
            out.append(MEMORY[name])
        elif name in FIELDS:
            out.append(FIELDS[name])
        else:
            desc = operands[name]
            if desc["insert"] not in ("NULL", "0"):
                return None
            mask = desc["mask"]
            assert mask and not mask & (mask + 1)
            kind = "Sim" if "PPC_OPERAND_SIGNED" in desc["flags"] else "Uim"
            out.append(f"{kind}({mask.bit_length()}, {desc['shift']})")
    return tuple(out)


def patterns(name, args, optional):
    # A form per legal operand count keeps the shared encoder's diagnostics
    # and allows the same mnemonic to have different fields on another CPU.
    yield args
    if not args:
        return
    if name in ("cmp", "cmpl", "cmpi", "cmpli") and len(args) == 4:
        yield args[:1] + args[2:]
    elif args in (["RSO", "RAOPT", "SHO"], ["RAOPT", "RBOPT"], ["CR", "BH"]):
        yield []
        if args == ["CR", "BH"]:
            yield ["CR"]
        else:
            for i in range(1, len(args)):
                yield args[:i]
    elif args[0] in optional:
        yield args[1:]
    elif args[-1] in optional:
        yield args[:-1]


def collect():
    operands, rows = p.read_binutils(profiles=True)
    optional = {k for k, v in operands.items() if "PPC_OPERAND_OPTIONAL" in v["flags"]}
    models = cpus()
    old = existing()
    base = defaultdict(int)
    extra = defaultdict(int)
    for row in rows:
        name, word = row["name"], row["word"]
        if name.endswith(("+", "-")) or word >> 32:
            continue
        mask = sum(1 << i for i, features in enumerate(models)
                   if row["required"] & features and not row["excluded"] & features)
        if not mask:
            continue
        if name in old:
            base[name] |= mask
            # Keep hand-written fields, except where the CPU selects a
            # different opcode or a profile-specific operand list.
            if name not in {"eieio", "lwsync", "mftb", "cmp", "cmpl", "cmpi", "cmpli", "sync"}:
                continue
        if name == "mftb":
            extra[name, word | (12 << 16) | (8 << 11), ("Rt",)] |= mask
            extra[name, word, ("Rt", "Spr")] |= mask
            continue
        for args in patterns(name, row["ops"], optional):
            fields = translate(operands, args)
            if fields is not None:
                extra[name, word, fields] |= mask
    return base, extra


def render():
    base, extra = collect()
    out = [
        "//! Generated by tools/tables/powerpc_classic.py from binutils 2.47.",
        "//! Each bit selects the corresponding model in MODELS.",
        "",
        "use super::insn::{Def, F::*, Rot::*, d};",
        "",
        "#[rustfmt::skip]",
        "pub(super) static MODELS: &[&str] = &[",
        *[f'    "{m}",' for m in MODELS],
        "];",
        "",
        "/// Availability of mnemonics that share the ordinary PPC table.",
        "#[rustfmt::skip]",
        "pub(super) static BASE: &[(&str, u32)] = &[",
        *[f'    ("{n}", 0x{mask:05x}),' for n, mask in sorted(base.items())],
        "];",
        "",
        "/// Additional encodings, sorted by mnemonic.",
        "#[rustfmt::skip]",
        "pub(super) static FORMS: &[(u32, Def)] = &[",
    ]
    for (name, word, fields), mask in sorted(extra.items()):
        pat = ", ".join(fields)
        out.append(f'    (0x{mask:05x}, d("{name}", 0x{word:08x}, &[{pat}], 0)),')
    out += ["];", ""]
    return "\n".join(out)


if __name__ == "__main__":
    if sys.argv[1:] == ["table"]:
        open(OUTPUT, "w").write(render())
    elif sys.argv[1:] == ["check"]:
        if open(OUTPUT).read() != render():
            sys.exit("Run tools/tables/powerpc_classic.py table")
    else:
        sys.exit("usage: powerpc_classic.py table|check")
