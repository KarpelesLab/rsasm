//! Commodore 65CE02 extensions, and the 45GS02 matrix in Appendix H of
//! the MEGA65 Book. MAP replaces the reserved AUG slot on 4510 descendants.

use super::*;

pub(super) const ROWS: &[(&str, Mode, u8)] = &[
    ("cle", Imp, 0x02),
    ("see", Imp, 0x03),
    ("tsy", Imp, 0x0b),
    ("inz", Imp, 0x1b),
    ("jsr", Ind, 0x22),
    ("jsr", AbsIndX, 0x23),
    ("tys", Imp, 0x2b),
    ("dez", Imp, 0x3b),
    ("neg", Acc, 0x42),
    ("asr", Acc, 0x43),
    ("asr", Zp, 0x44),
    ("asr", ZpX, 0x54),
    ("taz", Imp, 0x4b),
    ("tab", Imp, 0x5b),
    ("rts", Imm, 0x62),
    ("rtn", Imm, 0x62),
    ("bsr", CeRel16, 0x63),
    ("lbsr", CeRel16, 0x63),
    ("tza", Imp, 0x6b),
    ("tba", Imp, 0x7b),
    ("sta", StackY, 0x82),
    ("sty", AbsX, 0x8b),
    ("stx", AbsY, 0x9b),
    ("ldz", Imm, 0xa3),
    ("ldz", Abs, 0xab),
    ("ldz", AbsX, 0xbb),
    ("cpz", Imm, 0xc2),
    ("dew", Zp, 0xc3),
    ("asw", Abs, 0xcb),
    ("cpz", Zp, 0xd4),
    ("phz", Imp, 0xdb),
    ("cpz", Abs, 0xdc),
    ("lda", StackY, 0xe2),
    ("inw", Zp, 0xe3),
    ("row", Abs, 0xeb),
    ("rlw", Abs, 0xeb),
    ("phw", Imm, 0xf4),
    ("plz", Imp, 0xfb),
    ("phw", Abs, 0xfc),
];

// Ordinary conditional branches may grow to three bytes. LBcc, Bcc.W and
// Bcc.L force the wide instruction even when the target is nearby.
pub(super) fn branch(name: &str, out: &mut Vec<(Mode, u8)>) {
    let (base, force) = if let Some(b) = name.strip_prefix("lb") {
        (b, true)
    } else if let Some(b) = name.strip_prefix('b') {
        let base = b.strip_suffix(".w").or_else(|| b.strip_suffix(".l"));
        (base.unwrap_or(b), base.is_some())
    } else {
        return;
    };
    let op = match base {
        "pl" => 0x13,
        "mi" => 0x33,
        "vc" => 0x53,
        "vs" => 0x73,
        "ra" => 0x83,
        "cc" => 0x93,
        "cs" => 0xb3,
        "ne" => 0xd3,
        "eq" => 0xf3,
        _ => return,
    };
    if force || opcode_for(out, Rel).is_some() {
        out.push((CeRel16, op));
    }
}

// The Q operations use the corresponding A or memory opcode after two
// NEG bytes. The combinations reserved by the MEGA65 are not Q instructions.
pub(super) fn quad(name: &str) -> Option<&'static str> {
    Some(match name {
        "ldq" => "lda",
        "stq" => "sta",
        "orq" | "oraq" => "ora",
        "andq" => "and",
        "eorq" => "eor",
        "adcq" => "adc",
        "sbcq" => "sbc",
        "cmpq" | "cpq" => "cmp",
        "bitq" => "bit",
        "aslq" => "asl",
        "asrq" => "asr",
        "lsrq" => "lsr",
        "rolq" => "rol",
        "rorq" => "ror",
        "inq" | "incq" => "inc",
        "deq" | "decq" => "dec",
        _ => return None,
    })
}

pub(super) fn quad_forms(base: &str) -> Vec<(Mode, u8)> {
    let mut out = Vec::new();
    let shift = matches!(base, "asl" | "asr" | "lsr" | "rol" | "ror" | "inc" | "dec");
    for (mode, op) in forms(Ce02, base) {
        match mode {
            Zp | Abs => out.push((mode, op)),
            AbsX | ZpX if shift => out.push((mode, op)),
            Acc if shift => out.push((Quad, op)),
            IndZ => {
                out.extend([(ZpInd, op), (LongInd, op)]);
                // The ca65 and vasm spelling of LDQ explicitly names Z.
                if base == "lda" {
                    out.extend([(IndZ, op), (LongIndZ, op)]);
                }
            }
            _ => {}
        }
    }
    out
}

// C64 DTV, including the subset of NMOS undocumented instructions listed
// by the cc65 CPU guide. Pick one canonical encoding for duplicate opcodes.
pub(super) const DTV_ROWS: &[(&str, Mode, u8)] = &[
    ("bra", Rel, 0x12),
    ("sac", Imm, 0x32),
    ("sir", Imm, 0x42),
    ("anc", Imm, 0x0b),
    ("alr", Imm, 0x4b),
    ("arr", Imm, 0x6b),
    ("shy", AbsX, 0x9c),
    ("shx", AbsY, 0x9e),
    ("lax", IndX, 0xa3),
    ("lax", Zp, 0xa7),
    ("lax", Imm, 0xab),
    ("lax", Abs, 0xaf),
    ("lax", IndY, 0xb3),
    ("lax", ZpY, 0xb7),
    ("las", AbsY, 0xbb),
    ("lax", AbsY, 0xbf),
    ("axs", Imm, 0xcb),
    ("nop", Imm, 0x80),
    ("nop", Zp, 0x04),
    ("nop", ZpX, 0x14),
    ("nop", Abs, 0x0c),
    ("nop", AbsX, 0x1c),
];
