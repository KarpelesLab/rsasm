//! Synthetic instructions.
//!
//! This is how SPARC assembly is actually written. The hardware has no `mov`,
//! no `cmp` and no `nop`; what it has is `%g0`, a register that reads as zero
//! and throws away writes, and almost every synthetic below is some real
//! instruction with `%g0` in one of its three slots:
//!
//! ```text
//! nop            sethi 0, %g0        write nothing, nowhere
//! mov b, a       or    %g0, b, a     add nothing to b
//! cmp a, b       subcc a, b, %g0     subtract for the flags, discard the result
//! tst a          orcc  a, %g0, %g0   likewise
//! clr a          or    %g0, %g0, a
//! ret            jmpl  %i7 + 8, %g0  jump, discarding the return address
//! ```
//!
//! The `set` family can expand to several instructions to build constants
//! too wide for an immediate. See SPARC V9, table 37.

use super::encode::{self, Pending, Word};
use super::operand::{ImmPart, Operand, Split};
use super::reg::{self, Reg};
use crate::arch::AsmCtx;
use crate::section::Variant;
use crate::source::Span;

/// `op3` values the synthetics expand into.
const OR: u8 = 0x02;
const ORCC: u8 = 0x12;
const ADD: u8 = 0x00;
const SUB: u8 = 0x04;
const SUBCC: u8 = 0x14;
const ANDCC: u8 = 0x11;
const ANDN: u8 = 0x05;
const XOR: u8 = 0x03;
const XNOR: u8 = 0x07;
const JMPL: u8 = 0x38;
const STW: u8 = 0x04;
// The other widths `clr` comes in, from the same op3 column as `STW`.
const STB: u8 = 0x05;
const STH: u8 = 0x06;
const STX: u8 = 0x0e;

pub fn is_synthetic(name: &str) -> bool {
    matches!(
        name,
        "nop"
            | "mov"
            | "cmp"
            | "tst"
            | "clr"
            | "clrb"
            | "clrh"
            | "clrx"
            | "not"
            | "neg"
            | "inc"
            | "dec"
            | "btst"
            | "bset"
            | "bclr"
            | "btog"
            | "set"
            | "setuw"
            | "setsw"
            | "setx"
            | "ret"
            | "retl"
            | "jmp"
    )
}

pub fn assemble(cx: &mut AsmCtx<'_>, m: &str, span: Span, ops: &[Operand]) -> Option<Vec<Variant>> {
    match m {
        "nop" => {
            expect(cx, m, span, ops, 0)?;
            Some(encode::one(Word::plain(encode::format2(
                0,
                encode::OP2_SETHI,
                0,
            ))))
        }

        // `ret` returns from a routine that called `save`, so the return
        // address is in `%i7`; `retl` returns from a leaf, which never
        // rotated the window and still has it in `%o7`. Both skip the call's
        // delay slot, hence the `+ 8`.
        "ret" | "retl" => {
            expect(cx, m, span, ops, 0)?;
            let link = if m == "ret" { reg::I7 } else { reg::O7 };
            Some(encode::one(Word::plain(encode::format3(
                encode::OP_ALU,
                0,
                u32::from(JMPL),
                u32::from(link.num),
                encode::I_BIT | 8,
            ))))
        }

        "jmp" => {
            expect(cx, m, span, ops, 1)?;
            // `jmp` is `jmpl ..., %g0` and reads its target the same way,
            // which includes a bare value: that is `%g0 + value`.
            let addr = encode::target(cx, &ops[0])?;
            let (rs1, low, fixup) = encode::address(cx, &addr)?;
            Some(encode::one(word(
                encode::format3(encode::OP_ALU, 0, u32::from(JMPL), rs1, low),
                fixup,
            )))
        }

        "mov" => {
            expect(cx, m, span, ops, 2)?;
            mov(cx, ops)
        }

        "cmp" => {
            expect(cx, m, span, ops, 2)?;
            let rs1 = encode::int_reg(cx, &ops[0], "first source")?;
            alu(cx, SUBCC, rs1.num, &ops[1], 0)
        }

        "tst" => {
            expect(cx, m, span, ops, 1)?;
            let rs1 = encode::int_reg(cx, &ops[0], "operand")?;
            Some(encode::one(Word::plain(encode::format3(
                encode::OP_ALU,
                0,
                u32::from(ORCC),
                u32::from(rs1.num),
                0,
            ))))
        }

        "clr" | "clrb" | "clrh" | "clrx" => {
            expect(cx, m, span, ops, 1)?;
            // `clr [addr]` stores a zero word; `clrb`, `clrh` and `clrx`
            // store a byte, a half and a doubleword; `clr %reg` zeroes a
            // register.
            if let Some(rd) = ops[0].int_reg() {
                if m != "clr" {
                    cx.error(ops[0].span, format!("`{m}` takes an address"));
                    return None;
                }
                return Some(encode::one(Word::plain(encode::format3(
                    encode::OP_ALU,
                    u32::from(rd.num),
                    u32::from(OR),
                    0,
                    0,
                ))));
            }
            let Some(addr) = ops[0].as_addr() else {
                cx.error(ops[0].span, format!("`{m}` takes a register or an address"));
                return None;
            };
            let op3 = match m {
                "clrb" => STB,
                "clrh" => STH,
                "clrx" => STX,
                _ => STW,
            };
            let (rs1, low, fixup) = encode::address(cx, &addr)?;
            Some(encode::one(word(
                encode::format3(encode::OP_MEM, 0, u32::from(op3), rs1, low),
                fixup,
            )))
        }

        // `not` is `xnor x, %g0`; `neg` is `0 - x`. Written with one operand
        // they work in place.
        "not" | "neg" => {
            expect_range(cx, m, span, ops, &[1, 2])?;
            let src = encode::int_reg(cx, &ops[0], "source")?;
            let dst = if ops.len() == 2 {
                encode::int_reg(cx, &ops[1], "destination")?
            } else {
                src
            };
            let (op3, rs1, rs2) = if m == "not" {
                (XNOR, src.num, 0)
            } else {
                (SUB, 0, src.num)
            };
            Some(encode::one(Word::plain(encode::format3(
                encode::OP_ALU,
                u32::from(dst.num),
                u32::from(op3),
                u32::from(rs1),
                u32::from(rs2),
            ))))
        }

        // `inc`/`dec` default to a step of one: `inc %g1`, `inc 4, %g1`.
        "inc" | "dec" => {
            expect_range(cx, m, span, ops, &[1, 2])?;
            let op3 = if m == "inc" { ADD } else { SUB };
            let rd = encode::int_reg(cx, &ops[ops.len() - 1], "destination")?;
            if ops.len() == 1 {
                return Some(encode::one(Word::plain(encode::format3(
                    encode::OP_ALU,
                    u32::from(rd.num),
                    u32::from(op3),
                    u32::from(rd.num),
                    encode::I_BIT | 1,
                ))));
            }
            alu(cx, op3, rd.num, &ops[0], rd.num)
        }

        // The bit-twiddling group all read `value, register`, the opposite
        // order from the instructions they expand to.
        "btst" | "bset" | "bclr" | "btog" => {
            expect(cx, m, span, ops, 2)?;
            let rd = encode::int_reg(cx, &ops[1], "destination")?;
            let (op3, dst) = match m {
                "btst" => (ANDCC, 0),
                "bset" => (OR, rd.num),
                "bclr" => (ANDN, rd.num),
                _ => (XOR, rd.num),
            };
            alu(cx, op3, rd.num, &ops[0], dst)
        }

        "set" | "setuw" | "setsw" | "setx" => {
            if m != "set" && cx.state.bits < 64 {
                cx.error(span, format!("`{m}` requires SPARC V9"));
                return None;
            }
            expect(cx, m, span, ops, if m == "setx" { 3 } else { 2 })?;
            set(cx, m, ops)
        }

        _ => None,
    }
}

fn expect(cx: &mut AsmCtx<'_>, m: &str, span: Span, ops: &[Operand], n: usize) -> Option<()> {
    expect_range(cx, m, span, ops, &[n])
}

fn expect_range(
    cx: &mut AsmCtx<'_>,
    m: &str,
    span: Span,
    ops: &[Operand],
    want: &[usize],
) -> Option<()> {
    if want.contains(&ops.len()) {
        return Some(());
    }
    let want: Vec<String> = want.iter().map(|n| n.to_string()).collect();
    cx.error(
        span,
        format!(
            "`{m}` takes {} operand(s), but {} were given",
            want.join(" or "),
            ops.len()
        ),
    );
    None
}

fn word(w: u32, fixup: Option<Pending>) -> Word {
    match fixup {
        Some(f) => Word::fixed(w, f),
        None => Word::plain(w),
    }
}

/// `op3 rs1, src, rd` as a single format 3 word.
fn alu(cx: &mut AsmCtx<'_>, op3: u8, rs1: u8, src: &Operand, rd: u8) -> Option<Vec<Variant>> {
    let (low, fixup) = encode::source(cx, src)?;
    Some(encode::one(word(
        encode::format3(
            encode::OP_ALU,
            u32::from(rd),
            u32::from(op3),
            u32::from(rs1),
            low,
        ),
        fixup,
    )))
}

/// `mov`, which is `or %g0, src, rd` — except when either side is a state
/// register, where it becomes `rd %y` or `wr %g0, src, %y` instead.
fn mov(cx: &mut AsmCtx<'_>, ops: &[Operand]) -> Option<Vec<Variant>> {
    use super::insn::Form;
    use super::reg::RegClass::{Asr, State};
    let state = |r: super::reg::Reg| matches!(r.class, Asr | State);
    let span = ops[0].span.to(ops[1].span);
    if ops[0].reg().is_some_and(state) {
        return encode::encode(cx, "rd", span, Form::ReadAsr, ops);
    }
    if ops[1].reg().is_some_and(state) {
        return encode::encode(cx, "wr", span, Form::WriteAsr, ops);
    }
    let rd = encode::int_reg(cx, &ops[1], "destination")?;
    alu(cx, OR, 0, &ops[0], rd.num)
}

/// SPARC V9 table 37. The single signed immediate in a V8 `set` is
/// safe for any matching 32-bit pattern. On V9 that instruction would
/// sign-extend into bits 63:32, which `setuw` and its alias `set` clear.
fn set(cx: &mut AsmCtx<'_>, name: &str, ops: &[Operand]) -> Option<Vec<Variant>> {
    let Some(imm) = ops[0].imm() else {
        cx.error(
            ops[0].span,
            format!("`{name}` takes a constant or a symbol"),
        );
        return None;
    };
    if imm.part != ImmPart::Whole {
        cx.error(
            imm.span,
            format!(
                "`{name}` builds the whole value; drop the {}",
                imm.part.spelling()
            ),
        );
        return None;
    }
    let rd = encode::int_reg(cx, ops.last()?, "destination")?;
    let value = cx.constant(imm.expr);
    let mut words = Vec::with_capacity(if name == "setx" { 6 } else { 3 });
    let fixed = |word, kind| {
        Word::fixed(
            word,
            Pending {
                expr: imm.expr,
                kind,
                span: imm.span,
            },
        )
    };
    if name == "setx" {
        let tmp = encode::int_reg(cx, &ops[1], "temporary")?;
        match value {
            Some(v) if u32::try_from(v).is_ok() => {
                load_word(&mut words, rd, v as u32, false, false)
            }
            Some(v) if i32::try_from(v).is_ok() => load_word(&mut words, rd, v as u32, true, false),
            Some(v) if v as u32 == 0 => {
                load_word(&mut words, rd, (v >> 32) as u32, false, false);
                words.push(shift_upper(rd));
            }
            _ => {
                if tmp.num == 0 || tmp.num == rd.num {
                    cx.error(
                        ops[1].span,
                        "`setx` requires a writable temporary distinct from the destination",
                    );
                    return None;
                }
                if let Some(v) = value {
                    load_word(&mut words, tmp, (v >> 32) as u32, false, false);
                    load_word(&mut words, rd, v as u32, false, false);
                } else {
                    if cx.state.features & super::PIC != 0 {
                        cx.error(
                            imm.span,
                            "symbolic `setx` loads an absolute address; use a GOT load in PIC code",
                        );
                        return None;
                    }
                    words.extend([
                        fixed(sethi(tmp, 0), encode::split_fixup(Split::Hh)),
                        fixed(sethi(rd, 0), encode::split_fixup(Split::Lm)),
                        fixed(or_lo(tmp, 0), encode::split_fixup(Split::Hm)),
                        fixed(or_lo(rd, 0), encode::lo10_fixup()),
                    ]);
                }
                words.push(shift_upper(tmp));
                words.push(Word::plain(encode::format3(
                    encode::OP_ALU,
                    rd.num.into(),
                    OR.into(),
                    rd.num.into(),
                    tmp.num.into(),
                )));
            }
        }
    } else if let Some(v) = value {
        if !(-(1i64 << 31)..=(1i64 << 32) - 1).contains(&v) {
            cx.error(
                imm.span,
                format!("`{name}` value {v} does not fit in 32 bits"),
            );
            return None;
        }
        load_word(
            &mut words,
            rd,
            v as u32,
            name == "setsw",
            cx.state.bits == 32,
        );
    } else {
        words.extend([
            fixed(sethi(rd, 0), encode::hi22_fixup()),
            fixed(or_lo(rd, 0), encode::lo10_fixup()),
        ]);
        if name == "setsw" {
            words.push(sign_extend(rd));
        }
    }
    Some(vec![encode::variant(words)])
}

fn load_word(words: &mut Vec<Word>, rd: Reg, bits: u32, signed: bool, v8: bool) {
    let value = if signed || v8 {
        bits as i32 as i64
    } else {
        bits as i64
    };
    if (encode::SIMM13.0..=encode::SIMM13.1).contains(&value) {
        words.push(Word::plain(encode::format3(
            encode::OP_ALU,
            rd.num.into(),
            OR.into(),
            0,
            encode::I_BIT | (bits & 0x1fff),
        )));
        return;
    }
    words.push(Word::plain(sethi(rd, bits >> 10)));
    if bits & 0x3ff != 0 {
        words.push(Word::plain(or_lo(rd, bits)));
    }
    if signed && value < 0 {
        words.push(sign_extend(rd));
    }
}

fn shift_upper(rd: Reg) -> Word {
    // SLLX rd, 32, rd
    Word::plain(encode::format3(
        encode::OP_ALU,
        rd.num.into(),
        0x25,
        rd.num.into(),
        encode::I_BIT | 0x1000 | 32,
    ))
}

fn sign_extend(rd: Reg) -> Word {
    // SRA rd, %g0, rd
    Word::plain(encode::format3(
        encode::OP_ALU,
        rd.num.into(),
        0x27,
        rd.num.into(),
        0,
    ))
}

fn sethi(rd: Reg, imm22: u32) -> u32 {
    encode::format2(u32::from(rd.num), encode::OP2_SETHI, imm22)
}

fn or_lo(rd: Reg, lo: u32) -> u32 {
    encode::format3(
        encode::OP_ALU,
        u32::from(rd.num),
        u32::from(OR),
        u32::from(rd.num),
        encode::I_BIT | (lo & 0x3ff),
    )
}
