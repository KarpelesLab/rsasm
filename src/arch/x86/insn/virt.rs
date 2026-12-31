//! System virtualization and enclave instructions. See Intel SDM Vol. 2,
//! Intel APX §§6.26–6.28 and AMD64 APM Vol. 3, System Instruction Reference.

use super::{ADDR16, ADDR32, ModRm, NO_REX_W, NO64, NO66, ONLY64, Op, Tbl, add, d};

fn install_vmx(t: &mut Tbl) {
    for (name, pfx, ext) in [
        ("vmclear", 0x66, 6),
        ("vmptrld", 0, 6),
        ("vmptrst", 0, 7),
        ("vmxon", 0xf3, 6),
    ] {
        let row = d(vec![Op::M(8)], &[0x0f, 0xc7], ModRm::Ext(ext), 0);
        add(t, name, vec![row.pfx(pfx)]);
    }

    // The VMCS field index always occupies ModRM.reg. Both operands
    // have the mode's natural width, independent of REX.W and 66.
    for (width, flags) in [(4, NO64 | NO66), (8, ONLY64 | NO_REX_W)] {
        let index = Op::R(width);
        let data = Op::Rm(width);
        for (name, op, ops) in [
            ("vmread", 0x78, vec![data, index]),
            ("vmwrite", 0x79, vec![index, data]),
        ] {
            add(
                t,
                name,
                vec![d(ops, &[0x0f, op], ModRm::Reg, width * 8).flags(flags)],
            );
        }

        // INVEPT, INVVPID and INVPCID each read a 128-bit descriptor.
        // The selector is 32 bits outside long mode, even in .code16.
        for (name, op) in [("invept", 0x80), ("invvpid", 0x81), ("invpcid", 0x82)] {
            let row = d(vec![index, Op::M(16)], &[0x0f, 0x38, op], ModRm::Reg, 0);
            add(t, name, vec![row.pfx(0x66).flags(flags)]);
        }
    }
}

fn install_svm(t: &mut Tbl) {
    // Register names document implicit operands. The accumulator selects
    // the address width and can add a 67 prefix. The other names never
    // change size. PVALIDATE and RMP* allow older shortened spellings.
    for (name, pfx, op, trailing, short, mode) in [
        ("vmrun", 0, 0xd8, &[][..], false, 0),
        ("vmload", 0, 0xda, &[], false, 0),
        ("vmsave", 0, 0xdb, &[], false, 0),
        ("invlpga", 0, 0xdf, &["ecx"], false, 0),
        ("invlpgb", 0, 0xfe, &["ecx", "edx"], false, 0),
        ("pvalidate", 0xf2, 0xff, &["ecx", "edx"], true, 0),
        ("psmash", 0xf3, 0xff, &[], false, ONLY64),
        ("rmpadjust", 0xf3, 0xfe, &["rcx", "rdx"], true, ONLY64),
        ("rmpupdate", 0xf2, 0xfe, &["rcx"], true, ONLY64),
        ("rmpquery", 0xf3, 0xfd, &["rcx", "rdx"], false, ONLY64),
    ] {
        let row = |ops| {
            d(ops, &[0x0f, 0x01, op], ModRm::None, 0)
                .pfx(pfx)
                .flags(mode)
        };
        let mut defs = vec![row(vec![])];
        for (acc, flags) in [("rax", ONLY64), ("eax", ADDR32), ("ax", ADDR16 | NO64)] {
            if mode == ONLY64 && acc == "ax" {
                continue;
            }
            let mut ops = vec![Op::Fixed(acc)];
            if short {
                defs.push(row(ops.clone()).flags(flags));
            }
            ops.extend(trailing.iter().copied().map(Op::Fixed));
            defs.push(row(ops).flags(flags));
        }
        add(t, name, defs);
    }

    // The memory reference names an implicit address through RCX or
    // ECX. Its address width and segment are the only encoded fields.
    let acc = Op::Fixed("rax");
    let address = Op::StrSrc(0);
    for (name, op, ops) in [
        ("rmpupdate", 0xfe, vec![acc, address]),
        ("rmpread", 0xfd, vec![address, acc]),
    ] {
        let row = d(ops, &[0x0f, 0x01, op], ModRm::None, 0).pfx(0xf2);
        add(t, name, vec![row.flags(ONLY64)]);
    }
    add(
        t,
        "skinit",
        vec![d(
            vec![Op::Fixed("eax")],
            &[0x0f, 0x01, 0xde],
            ModRm::None,
            0,
        )],
    );
}

pub fn install(t: &mut Tbl) {
    for (name, pfx, byte, flags) in [
        ("vmcall", 0, 0xc1, 0),
        ("vmlaunch", 0, 0xc2, 0),
        ("vmresume", 0, 0xc3, 0),
        ("vmxoff", 0, 0xc4, 0),
        ("vmfunc", 0, 0xd4, 0),
        ("encls", 0, 0xcf, 0),
        ("enclu", 0, 0xd7, 0),
        ("enclv", 0, 0xc0, 0),
        ("tdcall", 0x66, 0xcc, 0),
        ("seamret", 0x66, 0xcd, ONLY64),
        ("seamops", 0x66, 0xce, ONLY64),
        ("seamcall", 0x66, 0xcf, ONLY64),
        ("vmmcall", 0, 0xd9, 0),
        ("stgi", 0, 0xdc, 0),
        ("clgi", 0, 0xdd, 0),
        ("skinit", 0, 0xde, 0),
        ("tlbsync", 0, 0xff, 0),
        ("vmgexit", 0xf3, 0xd9, 0),
    ] {
        let row = d(vec![], &[0x0f, 0x01, byte], ModRm::None, 0);
        add(t, name, vec![row.pfx(pfx).flags(flags)]);
    }
    install_vmx(t);
    install_svm(t);
}
