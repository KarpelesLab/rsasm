//! The MOS 6502 opcode table and encoder.
//!
//! # Where the table comes from
//!
//! Every opcode below is derived from the published MOS opcode matrix rather
//! than listed instruction by instruction. Sources:
//!
//! * MOS Technology, *MCS6500 Microcomputer Family Programming Manual*
//!   (January 1976): the per-instruction summaries, each listing the opcode
//!   of every addressing mode the instruction has.
//! * The `aaabbbcc` decomposition of that matrix, as laid out in Neil
//!   Parker's "The 6502/65C02/65C816 Instruction Set Decoded"
//!   (`llx.com/~nparker/a2/opcodes.html`), whose group tables for `cc = 01`,
//!   `10` and `00` are exactly `G1_MODES`, `G2_MODES` and `G0_MODES` below.
//!
//! The matrix is regular: an opcode byte splits as `aaabbbcc`, where `cc`
//! picks one of three groups, `bbb` the addressing mode *within* that group,
//! and `aaa` the operation. Encoding that regularity, rather than 151 hand
//! written rows, means a transcription slip shows up as a whole broken row —
//! and `tests/retro.rs` checks the generated map against an independently
//! written list of all 151 opcodes.
//!
//! # Syntax
//!
//! In the 8-bit dialect, the default, operands are written as ca65 writes
//! them, and zero page is chosen as ca65 chooses it: for a constant that fits
//! in a byte, a label declared in the zero page or placed there by `ORG`,
//! or a `<`, `>` or `^` byte selector. An undeclared forward reference is
//! absolute. ca65's `z:` and `a:` prefixes override the choice.
//!
//! ```text
//!   lda #$12       immediate           lda $12        zero page
//!   lda $1234,x    absolute,X          lda (ptr),y    indirect indexed
//!   lda a:$12      absolute, forced    lda z:fwd      zero page, forced
//!   lda <addr      zero page: the low byte of `addr`
//! ```
//!
//! Traditional 6502 syntax is unwritable in the GAS dialect, whose lexer
//! takes `#` to start a comment and has no `$`-prefixed hexadecimal (see the
//! module comment on [`super`]). There:
//!
//! ```text
//!   lda $12        immediate 0x12      (traditional: lda #$12)
//!   lda #0x12      the same, in the NASM dialect where `#` is a token
//!   lda 0x12       zero page
//!   lda 0x1234     absolute
//!   lda 0x12,x     zero page,X         sta 0x1234,y   absolute,Y
//!   asl a          accumulator         asl            the same
//!   jmp (0x1234)   indirect
//!   lda (0x12,x)   indexed indirect    lda (0x12),y   indirect indexed
//!   bne label      relative
//! ```

use super::Retro::{self, *};
use super::common::{self, Enc};
use crate::arch::{AsmCtx, InsnRequest};
use crate::cursor::Cursor;
use crate::expr::{BinOp, ExprKind, ExprRef, UnOp};
use crate::lexer::{Dialect, Punct};
use crate::section::Variant;
use crate::source::Span;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Mode {
    Imp,
    Acc,
    Imm,
    Zp,
    ZpX,
    ZpY,
    Abs,
    AbsX,
    AbsY,
    Ind,
    ZpInd,
    AbsIndX,
    IndX,
    IndY,
    Rel,
    Rel16,
    CeRel16,
    IndZ,
    LongIndZ,
    Quad,
    Stack,
    StackY,
    Long,
    LongX,
    LongInd,
    LongIndY,
    AbsLongInd,
}

mod commodore;
pub(super) mod wdc;

use Mode::*;

impl Mode {
    /// Operand bytes after the opcode.
    pub fn operand_len(self) -> usize {
        match self {
            Imp | Acc | Quad => 0,
            IndZ | LongIndZ | Imm | Zp | ZpX | ZpY | ZpInd | IndX | IndY | Rel | Stack | StackY
            | LongInd | LongIndY => 1,
            Abs | AbsX | AbsY | Ind | AbsIndX | Rel16 | CeRel16 | AbsLongInd => 2,
            Long | LongX => 3,
        }
    }

    /// How the mode is spelled in a diagnostic.
    fn describe(self) -> &'static str {
        match self {
            Imp => "implied",
            Acc => "accumulator",
            Imm => "immediate",
            Zp => "zero page",
            ZpX => "zero page,X",
            ZpY => "zero page,Y",
            Abs => "absolute",
            AbsX => "absolute,X",
            AbsY => "absolute,Y",
            Ind => "indirect",
            ZpInd => "(zero page)",
            AbsIndX => "(absolute,X)",
            IndX => "(indirect,X)",
            IndY => "(indirect),Y",
            Rel => "relative",
            Rel16 | CeRel16 => "long relative",
            IndZ => "(indirect),Z",
            LongIndZ => "[indirect],Z",
            Quad => "Q register",
            Stack => "stack relative",
            StackY => "(stack relative),Y",
            Long => "long",
            LongX => "long,X",
            LongInd => "[direct page]",
            LongIndY => "[direct page],Y",
            AbsLongInd => "[absolute]",
        }
    }
}

/// An address size written into the operand, as ca65's `z:` and `a:`.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Size {
    ZeroPage,
    Absolute,
    Far,
}

/// The index register an operand was suffixed with.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Index {
    X,
    Y,
}

// ---- the matrix -----------------------------------------------------------

/// `cc = 01`: the accumulator ALU group, the only group with no holes in its
/// mode column — except `STA #imm`, which would be a store to a constant.
const G1_OPS: [&str; 8] = ["ora", "and", "eor", "adc", "sta", "lda", "cmp", "sbc"];

/// `bbb` for `cc = 01`, in column order.
const G1_MODES: [Mode; 8] = [IndX, Zp, Imm, Abs, IndY, ZpX, AbsY, AbsX];

/// `bbb` for `cc = 10`. Columns 4 and 6 are unused by every official row.
const G2_MODES: [Option<Mode>; 8] = [
    Some(Imm),
    Some(Zp),
    Some(Acc),
    Some(Abs),
    None,
    Some(ZpX),
    None,
    Some(AbsX),
];

/// `bbb` for `cc = 00`. Column 2 is where the implied instructions live and
/// column 4 is where the branches do, so neither is a mode here.
const G0_MODES: [Option<Mode>; 8] = [
    Some(Imm),
    Some(Zp),
    None,
    Some(Abs),
    None,
    Some(ZpX),
    None,
    Some(AbsX),
];

/// `cc = 10`, as (mnemonic, `aaa`, the `bbb` columns that exist, the index
/// register columns 5 and 7 use).
///
/// `STX` and `LDX` are the reason the index register is a column property:
/// they index by Y where the shifts index by X, using the same `bbb` value.
const G2_ROWS: [(&str, u8, &[u8], Index); 8] = [
    ("asl", 0, &[1, 2, 3, 5, 7], Index::X),
    ("rol", 1, &[1, 2, 3, 5, 7], Index::X),
    ("lsr", 2, &[1, 2, 3, 5, 7], Index::X),
    ("ror", 3, &[1, 2, 3, 5, 7], Index::X),
    ("stx", 4, &[1, 3, 5], Index::Y),
    ("ldx", 5, &[0, 1, 3, 5, 7], Index::Y),
    ("dec", 6, &[1, 3, 5, 7], Index::X),
    ("inc", 7, &[1, 3, 5, 7], Index::X),
];

/// `cc = 00`, as (mnemonic, `aaa`, the `bbb` columns that exist). `aaa = 0`
/// is not a row: that quarter of the group is `BRK`, `JSR`, `RTI` and `RTS`,
/// which are listed among the irregular encodings below.
const G0_ROWS: [(&str, u8, &[u8]); 6] = [
    ("bit", 1, &[1, 3]),
    ("jmp", 2, &[3]),
    ("sty", 4, &[1, 3, 5]),
    ("ldy", 5, &[0, 1, 3, 5, 7]),
    ("cpy", 6, &[0, 1, 3]),
    ("cpx", 7, &[0, 1, 3]),
];

/// The eight branches are `xxy10000`: `xx` selects the flag and `y` the value
/// it is tested against. Listed here as (branch-if-clear, branch-if-set) per
/// flag, in flag order N, V, C, Z.
const BRANCH_ROWS: [(&str, &str); 4] = [
    ("bpl", "bmi"),
    ("bvc", "bvs"),
    ("bcc", "bcs"),
    ("bne", "beq"),
];

/// Everything the `aaabbbcc` decomposition does not reach: the single-byte
/// implied instructions that fill the `bbb = 010` and `bbb = 110` columns of
/// groups 0 and 2, plus `JSR abs` and the indirect `JMP`.
const IRREGULAR: [(&str, Mode, u8); 27] = [
    ("brk", Imp, 0x00),
    ("php", Imp, 0x08),
    ("clc", Imp, 0x18),
    ("jsr", Abs, 0x20),
    ("plp", Imp, 0x28),
    ("sec", Imp, 0x38),
    ("rti", Imp, 0x40),
    ("pha", Imp, 0x48),
    ("cli", Imp, 0x58),
    ("rts", Imp, 0x60),
    ("pla", Imp, 0x68),
    ("jmp", Ind, 0x6c),
    ("sei", Imp, 0x78),
    ("dey", Imp, 0x88),
    ("txa", Imp, 0x8a),
    ("tya", Imp, 0x98),
    ("txs", Imp, 0x9a),
    ("tay", Imp, 0xa8),
    ("tax", Imp, 0xaa),
    ("clv", Imp, 0xb8),
    ("tsx", Imp, 0xba),
    ("iny", Imp, 0xc8),
    ("dex", Imp, 0xca),
    ("cld", Imp, 0xd8),
    ("inx", Imp, 0xe8),
    ("nop", Imp, 0xea),
    ("sed", Imp, 0xf8),
];

/// Walks the whole official instruction set, calling `f` with each
/// (mnemonic, mode, opcode). The encoder and the completeness test both read
/// the matrix through this, so there is no second copy of it anywhere.
pub fn for_each_opcode(mut f: impl FnMut(&'static str, Mode, u8)) {
    for (aaa, op) in G1_OPS.iter().enumerate() {
        for (bbb, mode) in G1_MODES.iter().enumerate() {
            // `STA #imm` (0x89) would store the accumulator into a literal.
            if *op == "sta" && *mode == Imm {
                continue;
            }
            f(op, *mode, (aaa as u8) << 5 | (bbb as u8) << 2 | 0b01);
        }
    }
    for (op, aaa, cols, index) in G2_ROWS {
        for bbb in cols {
            let Some(mode) = G2_MODES[*bbb as usize] else {
                continue;
            };
            let mode = if index == Index::Y {
                match mode {
                    ZpX => ZpY,
                    AbsX => AbsY,
                    m => m,
                }
            } else {
                mode
            };
            f(op, mode, aaa << 5 | bbb << 2 | 0b10);
        }
    }
    for (op, aaa, cols) in G0_ROWS {
        for bbb in cols {
            let Some(mode) = G0_MODES[*bbb as usize] else {
                continue;
            };
            // `cc = 00`, so there is nothing to or in for the group.
            f(op, mode, aaa << 5 | bbb << 2);
        }
    }
    for (flag, (clear, set)) in BRANCH_ROWS.iter().enumerate() {
        f(clear, Rel, 0x10 | (flag as u8) << 6);
        f(set, Rel, 0x10 | (flag as u8) << 6 | 0x20);
    }
    for (op, mode, opcode) in IRREGULAR {
        f(op, mode, opcode);
    }
}

/// Whether `name`, lowercased, is a 6502 mnemonic.
pub fn is_mnemonic(name: &str) -> bool {
    has_mnemonic(Mos6502, name)
}

pub(super) fn has_mnemonic(cpu: Retro, name: &str) -> bool {
    !forms(cpu, name).is_empty()
        || bit_operation(cpu, name).is_some()
        || (matches!(cpu, W802 | W816) && matches!(name, "mvn" | "mvp"))
        || (cpu == HuC6280 && (name == "tst" || transfer(name).is_some()))
}

type OpcodeIndex = HashMap<&'static str, Vec<(Mode, u8)>>;

/// The parser checks the first word of each statement for a mnemonic. Build
/// each CPU's index once and share its mode lists with the encoder. The
/// target-name array and Retro discriminants come from the same declaration.
fn forms(cpu: Retro, mnemonic: &str) -> &'static [(Mode, u8)] {
    static INDEX: [OnceLock<OpcodeIndex>; super::NAMES.len()] =
        [const { OnceLock::new() }; super::NAMES.len()];
    INDEX[cpu as usize]
        .get_or_init(|| build_index(cpu))
        .get(mnemonic)
        .map_or(&[], Vec::as_slice)
}

fn build_index(cpu: Retro) -> OpcodeIndex {
    let mut out = OpcodeIndex::with_capacity(100);
    for_each_opcode(|name, mode, opcode| {
        out.entry(name).or_default().push((mode, opcode));
    });
    let mut add = |table: &[(&'static str, Mode, u8)]| {
        for &(name, mode, op) in table {
            out.entry(name).or_default().push((mode, op));
        }
    };
    match cpu {
        Mos6502 => return out,
        Dtv => {
            add(commodore::DTV_ROWS);
            // RLA and RRA share the NMOS ALU address columns, except for
            // immediate. Only the subset implemented by DTV is enabled.
            for (name, base) in [("rla", 0x23), ("rra", 0x63)] {
                let modes = out.entry(name).or_default();
                for (col, mode) in G1_MODES.into_iter().enumerate() {
                    if mode != Imm {
                        modes.push((mode, base | (col as u8) << 2));
                    }
                }
            }
            return out;
        }
        // WDC adds WAI and STP. The Rockwell bit instructions are
        // handled separately by bit_operation.
        Sc02 | Rc02 => {}
        C02 | W802 | W816 => {
            add(&[("wai", Imp, 0xcb), ("stp", Imp, 0xdb)]);
            if cpu != C02 {
                add(wdc::ROWS);
            }
        }
        Ce02 | Csg4510 | Mega65 => {
            add(commodore::ROWS);
            if cpu == Ce02 {
                add(&[("aug", Long, 0x5c)]);
            } else {
                add(&[("map", Imp, 0x5c), ("eom", Imp, 0xea)]);
            }
        }
        HuC6280 => add(&[
            ("sxy", Imp, 0x02),
            ("st0", Imm, 0x03),
            ("sax", Imp, 0x22),
            ("st1", Imm, 0x13),
            ("st2", Imm, 0x23),
            ("say", Imp, 0x42),
            ("tma", Imm, 0x43),
            ("bsr", Rel, 0x44),
            ("tam", Imm, 0x53),
            ("csl", Imp, 0x54),
            ("cla", Imp, 0x62),
            ("clx", Imp, 0x82),
            ("cly", Imp, 0xc2),
            ("csh", Imp, 0xd4),
            ("set", Imp, 0xf4),
        ]),
        _ => unreachable!(),
    }
    // The CMOS additions shared by the Rockwell, WDC and Hudson parts.
    add(&[
        ("tsb", Zp, 0x04),
        ("tsb", Abs, 0x0c),
        ("trb", Zp, 0x14),
        ("trb", Abs, 0x1c),
        ("inc", Acc, 0x1a),
        ("ina", Imp, 0x1a),
        ("dec", Acc, 0x3a),
        ("dea", Imp, 0x3a),
        ("bit", ZpX, 0x34),
        ("bit", AbsX, 0x3c),
        ("bit", Imm, 0x89),
        ("phy", Imp, 0x5a),
        ("stz", Zp, 0x64),
        ("stz", ZpX, 0x74),
        ("stz", Abs, 0x9c),
        ("stz", AbsX, 0x9e),
        ("ply", Imp, 0x7a),
        ("jmp", AbsIndX, 0x7c),
        ("bra", Rel, 0x80),
        ("phx", Imp, 0xda),
        ("plx", Imp, 0xfa),
    ]);
    if matches!(cpu, Ce02 | Csg4510 | Mega65) {
        add(commodore::BRANCHES);
    }
    for (row, name) in G1_OPS.into_iter().enumerate() {
        let modes = out.entry(name).or_default();
        let base = (row as u8) << 5;
        if matches!(cpu, Ce02 | Csg4510 | Mega65) {
            modes.push((IndZ, 0x12 | base));
            if cpu == Mega65 {
                modes.push((LongIndZ, 0x12 | base));
            }
        } else {
            modes.push((ZpInd, 0x12 | base));
        }
        if matches!(cpu, W802 | W816) {
            modes.extend([
                (Stack, base | 3),
                (LongInd, base | 7),
                (Long, base | 0x0f),
                (StackY, base | 0x13),
                (LongIndY, base | 0x17),
                (LongX, base | 0x1f),
            ]);
        }
    }
    if cpu == Mega65 {
        for &(name, base) in commodore::QUAD {
            let modes = commodore::quad_forms(base, &out[base]);
            out.insert(name, modes);
        }
    }
    out
}

fn opcode_for(forms: &[(Mode, u8)], mode: Mode) -> Option<u8> {
    forms.iter().find(|(m, _)| *m == mode).map(|(_, o)| *o)
}

// ---- operands -------------------------------------------------------------

enum Arg {
    Implied,
    Acc,
    Imm(ExprRef, Span),
    /// `expr`, `expr,x` or `expr,y`: zero page or absolute, decided by value
    /// unless the source named the size.
    Direct(ExprRef, Option<Index>, Option<Size>, Span),
    /// `(expr)`, `(expr,x)` or `(expr),y`.
    Indirect(ExprRef, Mode, Span),
}

fn parse_index(cx: &AsmCtx<'_>, toks: &[crate::lexer::Token]) -> Option<Index> {
    let [token] = toks else {
        return None;
    };
    match cx.name(token.ident()?) {
        "x" | "X" => Some(Index::X),
        "y" | "Y" => Some(Index::Y),
        _ => None,
    }
}

/// Strips ca65's address size prefix — `z:`, `zp:`, `zeropage:`, `a:`,
/// `abs:` or `absolute:` — from the front of an operand, in the 8-bit dialect.
///
/// `forms` is the instruction's addressing modes: a branch has only the
/// relative one, where the operand is a place to go rather than an address to
/// read, so naming its width is meaningless and ca65 and vasm both refuse it.
fn size_prefix<'t>(
    cx: &mut AsmCtx<'_>,
    forms: &[(Mode, u8)],
    toks: &'t [crate::lexer::Token],
    span: Span,
) -> (Option<Size>, &'t [crate::lexer::Token]) {
    if cx.dialect != Dialect::EightBit {
        return (None, toks);
    }
    let [word, colon, rest @ ..] = toks else {
        return (None, toks);
    };
    if !colon.is_punct(Punct::Colon) {
        return (None, toks);
    }
    let size = match word
        .ident()
        .map(|n| cx.name(n).to_ascii_lowercase())
        .as_deref()
    {
        Some("z" | "zp" | "zeropage") => Size::ZeroPage,
        Some("a" | "abs" | "absolute") => Size::Absolute,
        Some("f" | "far") => Size::Far,
        _ => return (None, toks),
    };
    if forms
        .iter()
        .any(|(m, _)| matches!(m, Rel | Rel16 | CeRel16))
    {
        cx.error(span, "a branch target has no address size to name");
        return (None, rest);
    }
    (Some(size), rest)
}

fn brackets(tokens: &[crate::lexer::Token]) -> Option<&[crate::lexer::Token]> {
    match tokens {
        [l, inner @ .., r] if l.is_punct(Punct::LBracket) && r.is_punct(Punct::RBracket) => {
            Some(inner)
        }
        _ => None,
    }
}

fn parse_operand(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, forms: &[(Mode, u8)]) -> Option<Arg> {
    let mut parts = insn.cursor().comma_slices();
    let whole = insn.span;
    match (parts.next(), parts.next(), parts.next()) {
        (None, _, _) => Some(Arg::Implied),
        (Some(part), None, _) => {
            let span = common::span_of(part, whole);
            let Some((first, after)) = part.split_first() else {
                cx.error(span, "expected an operand");
                return None;
            };
            // `asl a`. Only the shift group has an accumulator mode, so `a`
            // stays an ordinary symbol name everywhere else.
            if opcode_for(forms, Acc).is_some()
                && common::sole_ident(cx, part).as_deref() == Some("a")
            {
                return Some(Arg::Acc);
            }
            if opcode_for(forms, Quad).is_some()
                && common::sole_ident(cx, part).as_deref() == Some("q")
            {
                return Some(Arg::Acc);
            }
            // Both spellings of the immediate marker; see the module comment.
            // Where `$` is the location counter, only `#` is one.
            if first.is_punct(Punct::Hash)
                || (first.is_punct(Punct::Dollar) && !cx.dialect.dollar_is_here())
            {
                let e = common::expr_of(cx, after, span)?;
                return Some(Arg::Imm(e, span));
            }
            if let Some(inner) = brackets(part) {
                let mode = if opcode_for(forms, AbsLongInd).is_some() {
                    AbsLongInd
                } else {
                    LongInd
                };
                return Some(Arg::Indirect(common::expr_of(cx, inner, span)?, mode, span));
            }
            if common::parenthesised(part) {
                let inner = common::inside_parens(part);
                let mut items = Cursor::new(inner).comma_slices();
                match (items.next(), items.next(), items.next()) {
                    (_, None, _) => {}
                    (Some(base), Some(index), None) => {
                        if parse_index(cx, index) != Some(Index::X) {
                            cx.error(span, "expected `x` in an indexed indirect operand");
                            return None;
                        }
                        let e = common::expr_of(cx, base, span)?;
                        let mode = if opcode_for(forms, AbsIndX).is_some() {
                            AbsIndX
                        } else {
                            IndX
                        };
                        return Some(Arg::Indirect(e, mode, span));
                    }
                    _ => {
                        cx.error(span, "too many operands inside `( )`");
                        return None;
                    }
                }
                // `(expr)` is an indirect operand only where the instruction
                // has one; for everything else the parentheses are just
                // grouping, as in `lda (base+2)`.
                if opcode_for(forms, IndZ).is_some() && opcode_for(forms, ZpInd).is_none() {
                    cx.error(span, "indirect address requires a Y or Z index");
                    return None;
                }
                if let Some(mode) = [Ind, ZpInd]
                    .into_iter()
                    .find(|&m| opcode_for(forms, m).is_some())
                {
                    let e = common::expr_of(cx, inner, span)?;
                    return Some(Arg::Indirect(e, mode, span));
                }
            }
            if let Some(reg @ ("a" | "x" | "y")) = common::sole_ident(cx, part).as_deref() {
                cx.error(
                    span,
                    format!(
                        "`{reg}` is a register, and `{}` takes an address here",
                        cx.name(insn.mnemonic)
                    ),
                );
                return None;
            }
            let (size, part) = size_prefix(cx, forms, part, span);
            let e = common::expr_of(cx, part, span)?;
            Some(Arg::Direct(e, None, size, span))
        }
        (Some(base), Some(idx), None) => {
            let span = common::span_of(base, whole).to(common::span_of(idx, whole));
            if opcode_for(forms, IndZ).is_some()
                && common::sole_ident(cx, idx).as_deref() == Some("z")
            {
                let (arg, mode) = if let Some(inner) = brackets(base) {
                    (inner, LongIndZ)
                } else if common::parenthesised(base) {
                    (common::inside_parens(base), IndZ)
                } else {
                    cx.error(span, "expected an indirect operand before Z");
                    return None;
                };
                return Some(Arg::Indirect(common::expr_of(cx, arg, span)?, mode, span));
            }
            if opcode_for(forms, Stack).is_some()
                && matches!(common::sole_ident(cx, idx).as_deref(), Some("s" | "sp"))
            {
                return Some(Arg::Indirect(common::expr_of(cx, base, span)?, Stack, span));
            }
            let Some(index) = parse_index(cx, idx) else {
                cx.error(
                    common::span_of(idx, whole),
                    "expected `x` or `y` after the comma",
                );
                return None;
            };
            if let Some(inner) = brackets(base) {
                if index != Index::Y {
                    cx.error(span, "expected Y after a long indirect operand");
                    return None;
                }
                return Some(Arg::Indirect(
                    common::expr_of(cx, inner, span)?,
                    LongIndY,
                    span,
                ));
            }
            if common::parenthesised(base)
                && (opcode_for(forms, IndY).is_some() || opcode_for(forms, StackY).is_some())
            {
                if index != Index::Y {
                    cx.error(span, "an indirect operand can only be indexed by `y`");
                    return None;
                }
                let inner = common::inside_parens(base);
                let mut items = Cursor::new(inner).comma_slices();
                if let (Some(disp), Some(reg), None) = (items.next(), items.next(), items.next())
                    && matches!(common::sole_ident(cx, reg).as_deref(), Some("s" | "sp"))
                {
                    return Some(Arg::Indirect(
                        common::expr_of(cx, disp, span)?,
                        StackY,
                        span,
                    ));
                }
                let e = common::expr_of(cx, inner, span)?;
                return Some(Arg::Indirect(e, IndY, span));
            }
            let (size, base) = size_prefix(cx, forms, base, span);
            let e = common::expr_of(cx, base, span)?;
            Some(Arg::Direct(e, Some(index), size, span))
        }
        _ => {
            cx.error(insn.span, "too many operands");
            None
        }
    }
}

// ---- encoding -------------------------------------------------------------

pub fn assemble(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    mnemonic: &str,
) -> Option<Vec<Variant>> {
    assemble_for(Mos6502, cx, insn, mnemonic)
}

pub(super) fn assemble_for(
    cpu: Retro,
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    mnemonic: &str,
) -> Option<Vec<Variant>> {
    if cpu == Ce02 && mnemonic == "aug" && insn.operands.is_empty() {
        // AUG is a reserved four-byte NOP. An explicit argument can fill
        // its three reserved bytes.
        return Enc::op(&[0x5c, 0, 0, 0]).done();
    }
    if let Some((op, bit)) = bit_operation(cpu, mnemonic) {
        return encode_bit(cx, insn, mnemonic, op, bit);
    }
    if matches!(cpu, W802 | W816) && matches!(mnemonic, "mvn" | "mvp") {
        return wdc::block_move(cx, insn, mnemonic);
    }
    if cpu == HuC6280 {
        if let Some(op) = transfer(mnemonic) {
            let parts = common::operands(insn.operands);
            if parts.len() != 3 {
                return common::bad_operands(cx, insn.span, mnemonic);
            }
            let mut enc = Enc::op(&[op]);
            for p in parts {
                let span = common::span_of(p, insn.span);
                enc.imm16(common::expr_of(cx, p, span)?, span);
            }
            return enc.done();
        }
        if mnemonic == "tst" {
            return test_memory(cx, insn);
        }
    }
    let forms = forms(cpu, mnemonic);
    if forms.is_empty() {
        return common::unknown(cx, insn.mnemonic_span, cpu.identity().0, mnemonic);
    }
    if forms.iter().all(|(m, _)| *m == Imp) && !insn.operands.is_empty() {
        cx.error(insn.span, format!("`{mnemonic}` takes no operand"));
        return None;
    }
    let arg = parse_operand(cx, insn, forms)?;
    if let Arg::Direct(e, None, None, span) = arg
        && let Some(op) = opcode_for(forms, CeRel16)
    {
        let mut variants = vec![];
        if let Some(short) = opcode_for(forms, Rel) {
            let mut enc = Enc::op(&[short]);
            enc.rel8(e, span);
            variants.push(enc.into_variant());
        }
        let mut enc = Enc::op(&[op]);
        enc.rel16(e, span, 1);
        variants.push(enc.into_variant());
        return Some(variants);
    }

    let prefix = if cpu == Mega65 {
        match (
            mnemonic.ends_with('q') && commodore::QUAD.iter().any(|&(q, _)| q == mnemonic),
            matches!(arg, Arg::Indirect(_, LongInd | LongIndZ, _)),
        ) {
            (true, true) => &[0x42, 0x42, 0xea][..],
            (true, false) => &[0x42, 0x42],
            (false, true) => &[0xea],
            _ => &[],
        }
    } else {
        &[]
    };
    let mut result = match arg {
        Arg::Implied => {
            // A shift written without an operand means the accumulator, which
            // is how most 6502 sources spell it.
            let op = opcode_for(forms, Imp)
                .or_else(|| opcode_for(forms, Acc))
                .or_else(|| opcode_for(forms, Quad));
            match op {
                Some(op) => Enc::op(&[op]).done(),
                None => {
                    cx.error(insn.span, format!("`{mnemonic}` needs an operand"));
                    None
                }
            }
        }
        Arg::Acc => match opcode_for(forms, Acc).or_else(|| opcode_for(forms, Quad)) {
            Some(op) => Enc::op(&[op]).done(),
            None => common::bad_operands(cx, insn.span, mnemonic),
        },
        Arg::Imm(e, span) => match opcode_for(forms, Imm) {
            Some(op) => {
                let mut enc = Enc::op(&[op]);
                if matches!(cpu, W802 | W816) {
                    wdc::track_width(cx, mnemonic, e, span);
                }
                if mnemonic == "phw" || (matches!(cpu, W802 | W816) && wdc::wide(cx, mnemonic)) {
                    enc.data(cx, 2, e, span);
                } else {
                    enc.data(cx, 1, e, span);
                }
                enc.done()
            }
            None => {
                cx.error(span, format!("`{mnemonic}` has no immediate form"));
                None
            }
        },
        Arg::Indirect(e, mode, span) => match opcode_for(forms, mode) {
            Some(op) => {
                let mut enc = Enc::op(&[op]);
                if mode.operand_len() == 2 {
                    enc.data(cx, 2, e, span);
                } else if matches!(mode, Stack | StackY) {
                    enc.direct_page(cx, e, span);
                } else {
                    let offset = page_offset(cx, e, span);
                    enc.direct_page(cx, offset, span);
                }
                enc.done()
            }
            None => {
                cx.error(
                    span,
                    format!("`{mnemonic}` has no {} form", mode.describe()),
                );
                None
            }
        },
        Arg::Direct(e, index, size, span) => {
            direct(cx, mnemonic, forms, e, index, size, span)?.done()
        }
    }?;
    if !prefix.is_empty() {
        for v in &mut result {
            v.bytes.splice(..0, prefix.iter().copied());
            for f in &mut v.fixups {
                f.offset += prefix.len() as u32;
            }
        }
    }
    Some(result)
}

/// Encodes a `expr` / `expr,x` / `expr,y` operand, choosing between the zero
/// page and absolute forms.
fn direct(
    cx: &mut AsmCtx<'_>,
    mnemonic: &str,
    forms: &[(Mode, u8)],
    e: ExprRef,
    index: Option<Index>,
    size: Option<Size>,
    span: Span,
) -> Option<Enc> {
    // A branch has no other form to compete with.
    if index.is_none()
        && let Some(op) = opcode_for(forms, Rel)
    {
        let mut enc = Enc::op(&[op]);
        enc.rel8(e, span);
        return Some(enc);
    }

    if index.is_none()
        && let Some(op) = opcode_for(forms, Rel16)
    {
        let mut enc = Enc::op(&[op]);
        enc.rel16(e, span, 2);
        return Some(enc);
    }

    let (zp_mode, abs_mode) = match index {
        None => (Zp, Abs),
        Some(Index::X) => (ZpX, AbsX),
        Some(Index::Y) => (ZpY, AbsY),
    };
    let zp = opcode_for(forms, zp_mode);
    let abs = opcode_for(forms, abs_mode);

    let far = match index {
        None => opcode_for(forms, Long),
        Some(Index::X) => opcode_for(forms, LongX),
        Some(Index::Y) => None,
    };
    if let Some(op) = far
        && (size == Some(Size::Far)
            || (size.is_none() && (abs.is_none() || cx.address_now(e).is_some_and(|v| v > 0xffff))))
    {
        let mut enc = Enc::op(&[op]);
        enc.addr24(e, span);
        return Some(enc);
    }
    if size == Some(Size::Far) {
        cx.error(
            span,
            format!("`{mnemonic}` has no long form with this index"),
        );
        return None;
    }

    let offset = page_offset(cx, e, span);
    let zero_page = |op: u8| {
        let mut enc = Enc::op(&[op]);
        enc.direct_page(cx, offset, span);
        enc
    };
    let absolute = |op: u8| {
        let mut enc = Enc::op(&[op]);
        enc.data(cx, 2, e, span);
        enc
    };

    // The size the source asked for, where there is a form of that size.
    match (size, zp, abs) {
        (Some(Size::ZeroPage), Some(op), _) => return Some(zero_page(op)),
        (Some(Size::Absolute), _, Some(op)) => return Some(absolute(op)),
        (Some(Size::ZeroPage), None, _) => {
            cx.error(
                span,
                format!("`{mnemonic}` has no {} form", zp_mode.describe()),
            );
            return None;
        }
        (Some(Size::Absolute), _, None) => {
            cx.error(
                span,
                format!("`{mnemonic}` has no {} form", abs_mode.describe()),
            );
            return None;
        }
        _ => {}
    }

    // `<addr`, `>addr` and `^addr` are a byte whatever `addr` is, so ca65
    // gives them zero-page addressing, as it does a small constant.
    if let Some(op) = zp
        && matches!(
            cx.exprs.get(e).kind,
            ExprKind::Unary(UnOp::Low | UnOp::High | UnOp::Bank, _)
        )
    {
        return Some(zero_page(op));
    }

    // An unqualified address means the actual address, even when it fits
    // in a byte. With D = $2000 the instruction for address $0012 must
    // therefore use the absolute opcode. An explicit z: still names an offset.
    if let Some(op) = abs
        && cx.state.private != 0
        && cx
            .address_now(e)
            .is_some_and(|v| v < cx.state.private as i64)
    {
        return Some(absolute(op));
    }
    match (cx.address_now(offset), zp, abs) {
        (_, None, None) => {
            cx.error(
                span,
                format!("`{mnemonic}` has no {} form", abs_mode.describe()),
            );
            None
        }
        // Known now: pick the short form when it exists and the value is in
        // the zero page, and diagnose an address that cannot be reached at
        // all (`stx 0x1234,y` has no absolute form).
        (Some(v), Some(op), _) if (0..=0xff).contains(&v) => Some(zero_page(op)),
        (Some(_), _, Some(op)) => Some(absolute(op)),
        (Some(v), Some(_), None) => {
            cx.error(
                span,
                format!(
                    "`{mnemonic}` only has a {} form, and {v} is outside the zero page (0 to 255)",
                    zp_mode.describe()
                ),
            );
            None
        }
        // A zero-page declaration gives the width even while the final
        // address is unknown. The fixup will check the address at layout.
        (None, Some(z), _) if zero_page_symbol(cx, e) => Some(zero_page(z)),
        // Not known yet — a label, or an equate defined further down. The
        // natural answer is to offer both forms and let relaxation pick, but
        // that is wrong under `--base`: the layout pass relaxes with every
        // section at address 0 and only applies the base afterwards, so a
        // label at offset 0x13 of a ROM based at 0x8000 would be judged to be
        // in the zero page and then fail to fit. So a symbolic operand takes
        // the absolute form, which is always correct and costs one byte.
        // Zero-page variables defined before use still get the short form
        // above, as do labels at an address `ORG` fixed. This is also ca65's
        // rule: it assembles in one pass, and a forward reference is
        // absolute there too.
        (None, _, Some(a)) => Some(absolute(a)),
        // No absolute form to fall back on (`stx sym,y`, `lda (sym),y`): the
        // final fixup check, which does see real addresses, will diagnose a
        // symbol that is not in the zero page.
        (None, Some(z), None) => Some(zero_page(z)),
    }
}

fn zero_page_symbol(cx: &AsmCtx<'_>, e: ExprRef) -> bool {
    if cx.dialect != Dialect::EightBit {
        return false;
    }
    // Follow equates and constant addends. A difference between labels
    // carries no address-size promise from either of its terms.
    let Some(crate::expr::Value {
        plus: Some(id),
        minus: None,
        ..
    }) = crate::expr::SymbolEnv::new(cx.exprs, cx.symbols).value(e)
    else {
        return false;
    };
    cx.symbols.get(id).zero_page
        || cx
            .label_position(id)
            .is_some_and(|(section, _)| cx.sections[section.0 as usize].zero_page)
}

// The direct page starts at $2000 on the HuC6280. Permit both the offset
// and the complete address. Keep the subtraction in the fixup for labels.
fn page_offset(cx: &mut AsmCtx<'_>, e: ExprRef, span: Span) -> ExprRef {
    let base = cx.state.private;
    if base == 0
        || cx
            .address_now(e)
            .is_some_and(|v| (0..=255).contains(&v) && v < base as i64)
        || matches!(
            cx.exprs.get(e).kind,
            ExprKind::Unary(UnOp::Low | UnOp::High | UnOp::Bank, _)
        )
    {
        return e;
    }
    let base = cx.exprs.alloc(ExprKind::Int(base), span);
    cx.exprs.alloc(ExprKind::Binary(BinOp::Sub, e, base), span)
}

// Rockwell bit numbers occupy opcode bits 4..6. Accept both "bbr3 zp,to"
// and "bbr 3,zp,to", but never assign these slots to a W65C816.
fn bit_operation(cpu: Retro, name: &str) -> Option<(u8, Option<u8>)> {
    if !matches!(cpu, C02 | Rc02 | Ce02 | Csg4510 | Mega65 | HuC6280) {
        return None;
    }
    let (name, bit) = name.split_at_checked(3)?;
    let op = match name {
        "rmb" => 0x07,
        "smb" => 0x87,
        "bbr" => 0x0f,
        "bbs" => 0x8f,
        _ => return None,
    };
    match bit.as_bytes() {
        [] => Some((op, None)),
        [b @ b'0'..=b'7'] => Some((op, Some(b - b'0'))),
        _ => None,
    }
}

fn encode_bit(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    name: &str,
    op: u8,
    bit: Option<u8>,
) -> Option<Vec<Variant>> {
    let parts = common::operands(insn.operands);
    let mut parts = parts.as_slice();
    let branch = op & 8 != 0;
    if parts.len() != 1 + usize::from(branch) + usize::from(bit.is_none()) {
        return common::bad_operands(cx, insn.span, name);
    }
    let bit = if let Some(b) = bit {
        b
    } else {
        let arg = parts[0];
        parts = &parts[1..];
        let span = common::span_of(arg, insn.span);
        let e = common::expr_of(cx, arg, span)?;
        let Some(b @ 0..=7) = cx.constant(e) else {
            cx.error(span, "expected a constant bit number from 0 to 7");
            return None;
        };
        b as u8
    };
    let mut enc = Enc::op(&[op | bit << 4]);
    let span = common::span_of(parts[0], insn.span);
    let e = common::expr_of(cx, parts[0], span)?;
    let offset = page_offset(cx, e, span);
    enc.direct_page(cx, offset, span);
    if branch {
        let span = common::span_of(parts[1], insn.span);
        enc.rel8(common::expr_of(cx, parts[1], span)?, span);
    }
    enc.done()
}

fn transfer(name: &str) -> Option<u8> {
    Some(match name {
        "tii" => 0x73,
        "tdd" => 0xc3,
        "tin" => 0xd3,
        "tia" => 0xe3,
        "tai" => 0xf3,
        _ => return None,
    })
}

// HuC6280 TST is a direct memory operand preceded by an immediate mask.
fn test_memory(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>) -> Option<Vec<Variant>> {
    let parts = common::operands(insn.operands);
    let [mask, _, ..] = parts.as_slice() else {
        return common::bad_operands(cx, insn.span, "tst");
    };
    let [hash, value @ ..] = *mask else {
        return common::bad_operands(cx, insn.span, "tst");
    };
    if !hash.is_punct(Punct::Hash) {
        return common::bad_operands(cx, insn.span, "tst");
    }
    let mask_span = common::span_of(mask, insn.span);
    let mask_value = common::expr_of(cx, value, mask_span)?;
    let memory = InsnRequest {
        operands: &insn.operands[mask.len() + 1..],
        ..*insn
    };
    let forms = [(Zp, 0x83), (ZpX, 0xa3), (Abs, 0x93), (AbsX, 0xb3)];
    let Arg::Direct(e, index, size, span) = parse_operand(cx, &memory, &forms)? else {
        return common::bad_operands(cx, insn.span, "tst");
    };
    let mut memory = direct(cx, "tst", &forms, e, index, size, span)?;
    let mut enc = Enc::op(&[memory.bytes.remove(0)]);
    enc.data(cx, 1, mask_value, mask_span);
    enc.bytes.extend(memory.bytes);
    for f in &mut memory.fixups {
        f.offset += 1;
    }
    enc.fixups.extend(memory.fixups);
    enc.done()
}
