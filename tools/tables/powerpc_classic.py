#!/usr/bin/env python3
"""Derive POWER, PowerPC and VLE profile masks and forms from binutils 2.47.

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
CORPUS = os.path.join(p.ROOT, "tools", "xas-diff", "ppcvle.txt")
MODELS = ["pwr", "pwr2", "403", "405", "440", "601", "603", "620", "7400",
          "7450", "750cl", "860", "booke", "e300", "e500", "e500mc", "750", "vle"]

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
            features = set(re.findall(r"PPC_OPCODE_\w+", flags))
            if model == "vle":
                # The mode bit is in the second (sticky) column. Omitting it
                # would make classic-only instructions such as addi available.
                features.add("PPC_OPCODE_VLE")
            out.append(sum(bits[k] for k in features))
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


def translate(operands, fields, mapping=FIELDS, memory=MEMORY):
    out = []
    it = iter(fields)
    for name in it:
        if name in memory:
            assert next(it) in ("RA", "RA0", "RX")
            out.append(memory[name])
        elif name in mapping:
            out.append(mapping[name])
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


# The explicit VLE entries occupy a separate opcode table. Use the ordinary
# fields where layouts coincide, including the paired rotate aliases.
VLE_FIELDS = dict(FIELDS, RX="Vle(Rx)", RY="Vle(Ry)", RZ="Vle(Ry)",
                  ARX="Vle(Arx)", ARY="Vle(Ary)", OIMM5="Vle(Offset5)",
                  CRD="CrfD", CR="CrfS", CRD32="Vle(Crd)", CRS="Vle(Crs)",
                  BT="CrbD", BA="CrbA", BB="CrbB", BAB="CrbAB", BTAB="CrbAll",
                  B8="Vle(Rel8)", B15="Vle(Rel15)", B24="Vle(Rel24Vle)",
                  NSI="NegSimm", SCLSCI8="Vle(Sci8)", SCLSCI8N="Vle(NegSci8)",
                  VLEUIMM="Vle(UimmD)", VLESIMM="Vle(SimmD)", VLENSIMM="Vle(NegSimmD)",
                  VLEUIMML="Vle(UimmA)", IMM20="Vle(Li20)", MB="Mb5",
                  RRWn="RotN(Rotrwi)", CRWn="RotN(Clrrwi)")
VLE_MEMORY = dict(MEMORY, D8="Vle(Mem8)", SE_SD="Vle(MemScaled(1))",
                  SE_SDH="Vle(MemScaled(2))", SE_SDW="Vle(MemScaled(4))")
VLE_ROTATE = {"e_extlwi": "Extlwi", "e_extrwi": "Extrwi", "e_inslwi": "Inslwi",
              "e_insrwi": "Insrwi", "e_clrlslwi": "Clrlslwi"}


def vle_forms():
    operands, rows = p.read_binutils(profiles=True, vle=True)
    for row in rows:
        name, word, args = row["name"], row["word"], row["ops"]
        if name in VLE_ROTATE:
            yield name, word, ("Ra", "Rt", f"RotNB({VLE_ROTATE[name]})")
            continue
        fields = translate(operands, args, VLE_FIELDS, VLE_MEMORY)
        assert fields is not None, row
        yield name, word, fields
        if name == "e_rlwinm":
            yield name, word, fields[:3] + ("Mask32",)
        elif args and args[0] == "CRS":
            yield name, word, fields[1:]
        elif name in ("e_sc", "e_mcrf"):
            yield name, word, fields[:-1]


# Embedded auxiliary processor IDs come from the opcode's required features.
APUS = {"PPCISEL": "Isel", "PPCPMR": "Pmr", "PPCRFMCI": "MachineCheck",
        "PPCCHLK": "CacheLock", "PPCSPE": "Spe", "PPCEFS": "Efs",
        "PPCBRLK": "BranchLock"}


def collect():
    operands, rows = p.read_binutils(profiles=True)
    optional = {k for k, v in operands.items() if "PPC_OPERAND_OPTIONAL" in v["flags"]}
    models = cpus()
    # System opcodes such as wait, dcbt and mfpir have different
    # encodings or operand lists on classic CPUs. Derive the profile
    # entries independently of the modern system forms.
    old = existing() - {e["name"] for e in p.choose(operands, rows) if e["system"]}
    base = defaultdict(int)
    extra = defaultdict(int)
    apus = {}
    for row in rows:
        name, word = row["name"], row["word"]
        if name.endswith(("+", "-")) or word >> 32:
            continue
        mask = sum(1 << i for i, features in enumerate(models)
                   if row["required"] & features and not row["excluded"] & features)
        if not mask:
            continue
        for feature in row["cpu"].split("|"):
            if feature in APUS:
                apus[name, word] = APUS[feature]
        # BASE stores only a CPU mask. Keep the embedded form for APU
        # instructions even when the generic table has the same encoding,
        # so selecting e500 or VLE still records the unit in the ELF note.
        if name in old and (name, word) not in apus:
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
    for form in vle_forms():
        extra[form] |= 1 << MODELS.index("vle")
        apus[form[:2]] = "Vle"
    return base, extra, apus


def render():
    base, extra, apus = collect()
    out = [
        "//! Generated by tools/tables/powerpc_classic.py from binutils 2.47.",
        "//! Each bit selects the corresponding model in MODELS.",
        "",
        "use super::apu::Apu;",
        "use super::insn::{Def, F::*, Rot::*, Rot2::*, VleField::*, d};",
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
        apu = apus.get((name, word))
        suffix = f".with_apu(Apu::{apu})" if apu else ""
        out.append(f'    (0x{mask:05x}, d("{name}", 0x{word:08x}, &[{pat}], 0){suffix}),')
    out += ["];", ""]
    return "\n".join(out)


def vle_corpus():
    """Produce one example for each accepted spelling and operand count."""
    lines = ["# Generated by tools/tables/powerpc_classic.py corpus."]
    values = {
        "Vle(Rx)": "25", "Vle(Ry)": "7", "Vle(Arx)": "18", "Vle(Ary)": "11",
        "Vle(MemScaled(1))": "13(31)", "Vle(MemScaled(2))": "30(24)",
        "Vle(MemScaled(4))": "48(7)", "Vle(Mem8)": "-27(2)", "MemD": "-280(4)",
        "Vle(Rel8)": ".+8", "Vle(Rel15)": ".-24", "Vle(Rel24Vle)": ".+65536",
        "Vle(Offset5)": "32", "Vle(Crd)": "3", "Vle(Crs)": "2",
        "Vle(Sci8)": "0xab0000", "Vle(NegSci8)": "1",
        "Vle(UimmA)": "0xe39a", "Vle(UimmD)": "0xc35a",
        "Vle(SimmD)": "-0x3170", "Vle(NegSimmD)": "0x1680", "Vle(Li20)": "0x73214",
        "Simm": "-16333", "NegSimm": "10420", "Mask32": "0x7fff00",
    }
    for name, _, fields in vle_forms():
        args = []
        for field in fields:
            if field.startswith("Uim("):
                value = "1"
            elif field.startswith("RotNB("):
                value = "8,3"
            elif field.startswith("RotN("):
                value = "5"
            else:
                value = values.get(field, str(3 + len(args)))
            args.append(value)
        lines.append((name + " " + ",".join(args)).rstrip())
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    if sys.argv[1:] == ["table"]:
        open(OUTPUT, "w").write(render())
    elif sys.argv[1:] == ["corpus"]:
        open(CORPUS, "w").write(vle_corpus())
    elif sys.argv[1:] == ["check"]:
        if open(OUTPUT).read() != render():
            sys.exit("Run tools/tables/powerpc_classic.py table")
        if open(CORPUS).read() != vle_corpus():
            sys.exit("Run tools/tables/powerpc_classic.py corpus")
    else:
        sys.exit("usage: powerpc_classic.py table|corpus|check")
