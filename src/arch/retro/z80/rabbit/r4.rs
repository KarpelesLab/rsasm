//! Rabbit 4000 native mode. See chapter 5 of the Digi reference for the
//! main, ED, DD/FD, 6D (pointers), and 7F (moved Z80 instructions) pages.

use super::*;

pub(super) fn extra(m: &str) -> bool {
    matches!(
        m,
        "cbm"
            | "clr"
            | "convc"
            | "convd"
            | "dwjnz"
            | "flag"
            | "ibox"
            | "jre"
            | "ldf"
            | "ldl"
            | "llcall"
            | "lljp"
            | "rlb"
            | "rrb"
            | "sbox"
            | "setsysp"
            | "setusrp"
            | "sjp"
            | "sll"
            | "test"
    )
}

pub(super) fn ptr(reg: &str) -> Option<u8> {
    position(&["pw", "px", "py", "pz"], reg)
}

fn pair(reg: &str) -> Option<u8> {
    position(&["bc", "de", "ix", "iy"], reg)
}

fn page(reg: &str) -> Option<u8> {
    match reg {
        "bcde" => Some(0xdd),
        "jkhl" => Some(0xfd),
        _ => None,
    }
}

// 7F is a prefix in native mode. Short LD r,A and LD A,r remain available
// except for LD A,A, which would itself be the prefix.
pub(super) fn moved(op: u8) -> bool {
    match op {
        0x40..=0x7e => op & 7 < 6 && (op >> 3) & 7 < 6,
        // OR A and XOR A also retain one-byte forms (pages 267 and 379).
        0xaf | 0xb7 => false,
        0x7f..=0xbf => true,
        _ => false,
    }
}

fn condition(reg: &str) -> Option<u8> {
    Some(match reg {
        "gt" => 0xa0,
        "gtu" => 0xa8,
        "lt" => 0xb0,
        "v" => 0xb8,
        "nz" => 0xc0,
        "z" => 0xc8,
        "nc" => 0xd0,
        "c" => 0xd8,
        _ => return None,
    })
}

fn branch(m: &str, args: &[Op]) -> Option<Enc> {
    let (cc, rest) = if let [first, rest @ ..] = args
        && let Some(c) = condition(first.reg())
    {
        (Some(c), rest)
    } else {
        (None, args)
    };
    match (m, rest) {
        ("flag", [a]) if a.reg() == "hl" => Some(Enc::op(&[0xed, cc? | 4])),
        ("jre", [target]) => {
            let mut enc = if let Some(cc) = cc {
                Enc::op(&[0xed, cc | 3])
            } else {
                Enc::op(&[0x98])
            };
            enc.rel16(target.imm()?, target.span, 2);
            Some(enc)
        }
        ("jr" | "jp", [target]) if cc? < 0xc0 => {
            let mut enc = Enc::op(&[cc? | if m == "jp" { 2 } else { 0 }]);
            if m == "jp" {
                enc.imm16(target.imm()?, target.span);
            } else {
                enc.rel8(target.imm()?, target.span);
            }
            Some(enc)
        }
        ("llcall", [a])
            if a.memory
                && a.base == "jkhl"
                && a.value.is_none()
                && a.index.is_empty()
                && cc.is_none() =>
        {
            Some(Enc::op(&[0xed, 0xfa]))
        }
        ("llcall" | "lljp", _) => {
            let mut enc = match (m, cc) {
                ("lljp", Some(c)) => Enc::op(&[0xed, c | 2]),
                ("lljp", None) => Enc::op(&[0x87]),
                ("llcall", None) => Enc::op(&[0x8f]),
                _ => return None,
            };
            match rest {
                [page, addr] => {
                    enc.imm16(addr.imm()?, addr.span);
                    enc.imm16(page.imm()?, page.span);
                }
                [addr] => enc.imm32(addr.imm()?, addr.span),
                _ => return None,
            }
            Some(enc)
        }
        _ => None,
    }
}

// Digi's SJP pseudo-instruction (page 346) selects JR, JP or LJP. Let
// layout relax the jump even when the label is defined later in the file.
pub(super) fn smart_jump(target: ExprRef, span: Span) -> Vec<Variant> {
    let mut jr = Enc::op(&[0x18]);
    jr.rel8(target, span);
    let mut jp = Enc::op(&[0xc3]);
    jp.imm16(target, span);
    let mut ljp = Enc::op(&[0xc7]);
    ljp.addr24(target, span);
    vec![jr.into_variant(), jp.into_variant(), ljp.into_variant()]
}

pub(super) fn encode(cx: &AsmCtx<'_>, m: &str, args: &[Op]) -> Option<Enc> {
    match args {
        _ if matches!(m, "jr" | "jp" | "jre" | "llcall" | "lljp" | "flag") => branch(m, args),
        [a] => unary(m, a),
        [d, s] if matches!(m, "ld" | "ldf" | "ldl") => load(m, d, s),
        // Chapter 5 uses RLA/RRA 8 for the byte rotates called RLB/RRB in
        // the detailed instruction descriptions.
        [d, s] if matches!(m, "rla" | "rra") && cx.constant(d.imm()?)? == 8 => Some(Enc::op(&[
            page(s.reg())?,
            if m == "rla" { 0x6f } else { 0x7f },
        ])),
        [d, s] if position(&ROT, m).is_some() && page(s.reg()).is_some() => {
            let op = (position(&ROT, m)? << 4) + 0x48;
            let count = cx.constant(d.imm()?)?;
            if !matches!(count, 1 | 2 | 4) && !(count == 8 && matches!(m, "rlc" | "rrc")) {
                return None;
            }
            Some(Enc::op(&[page(s.reg())?, op + (count - 1) as u8]))
        }
        [d, s] => {
            let code = match (m, d.reg(), s.reg()) {
                ("add", "hl", "jk") => 0x65,
                ("sub", "hl", "jk") => 0x45,
                ("sub", "hl", "de") => 0x55,
                ("xor", "hl", "de") => 0x54,
                ("cp", "hl", "de") => 0xed48,
                ("cp", "hl", _) => {
                    let mut enc = Enc::op(&[0x48]);
                    enc.disp8(s.imm()?, s.span);
                    return Some(enc);
                }
                ("add", "jkhl", "bcde") => 0xedc6,
                ("sub", "jkhl", "bcde") => 0xedd6,
                ("and", "jkhl", "bcde") => 0xede6,
                ("or", "jkhl", "bcde") => 0xedf6,
                ("xor", "jkhl", "bcde") => 0xedee,
                ("cp", "jkhl", "bcde") => 0xed58,
                ("ex", "bc", "hl") => 0xb3,
                ("ex", "bc'", "hl") => 0xed74,
                ("ex", "jk", "hl") => 0xb9,
                ("ex", "jk'", "hl") => 0xed7c,
                ("ex", "jkhl", "bcde") => 0xb4,
                ("rlb" | "rrb", "a", r) => {
                    return Some(Enc::op(&[page(r)?, if m == "rlb" { 0x6f } else { 0x7f }]));
                }
                _ => return None,
            };
            Some(opcode(code))
        }
        _ => None,
    }
}

fn opcode(code: u16) -> Enc {
    if code > 255 {
        Enc::op(&code.to_be_bytes())
    } else {
        Enc::op(&[code as u8])
    }
}

fn unary(m: &str, a: &Op) -> Option<Enc> {
    let reg = a.reg();
    let code = match (m, reg) {
        ("clr", "hl") => 0xbf,
        ("rl", "bc") => 0x62,
        ("rr", "bc") => 0x63,
        ("rl", "hl") => 0x42,
        ("rlc", "bc") => 0x60,
        ("rrc", "bc") => 0x61,
        ("rlc", "de") => 0x50,
        ("rrc", "de") => 0x51,
        ("neg", "hl") => 0x4d,
        ("test", "hl") => 0x4c,
        ("test", "bc") => 0xed4c,
        ("test", "ix") => 0xdd4c,
        ("test", "iy") => 0xfd4c,
        ("sbox", "a") => 0xed02,
        ("ibox", "a") => 0xed12,
        ("call", _) if a.memory && a.index.is_empty() && a.value.is_none() => {
            return Some(Enc::op(&[index_page(&a.base)?, 0xea]));
        }
        ("push" | "pop" | "convc" | "convd", r) if ptr(r).is_some() => {
            let base = match m {
                "push" => 0xc5,
                "pop" => 0xc1,
                "convc" => 0x0e,
                _ => 0x0f,
            };
            return Some(Enc::op(&[0xed, base | ptr(r)? << 4]));
        }
        ("push" | "pop" | "neg" | "test", r) if page(r).is_some() => {
            let op = match m {
                "push" => 0xf5,
                "pop" => 0xf1,
                "neg" => 0x4d,
                _ => 0x5c,
            };
            return Some(Enc::op(&[page(r)?, op]));
        }
        ("push" | "setsysp" | "setusrp" | "dwjnz" | "cbm", _) => {
            let op = match m {
                "push" => 0xa5,
                "setsysp" => 0xb1,
                "setusrp" => 0xb5,
                "dwjnz" => 0x10,
                _ => 0x00,
            };
            let mut enc = Enc::op(&[0xed, op]);
            let e = a.imm()?;
            match m {
                "dwjnz" => enc.rel8(e, a.span),
                "cbm" => enc.imm8(e, a.span),
                _ => enc.imm16(e, a.span),
            }
            return Some(enc);
        }
        _ => return None,
    };
    Some(opcode(code))
}

fn load(m: &str, d: &Op, s: &Op) -> Option<Enc> {
    let (reg, mem, store) = if d.memory {
        (s.reg(), d, true)
    } else {
        (d.reg(), s, false)
    };
    let b = u8::from(store);
    if m == "ldf" {
        if !mem.memory || !mem.base.is_empty() {
            return None;
        }
        let mut enc = match reg {
            "a" => Enc::op(&[if store { 0x8a } else { 0x9a }]),
            "hl" => Enc::op(&[if store { 0x82 } else { 0x92 }]),
            r if page(r).is_some() => Enc::op(&[page(r)?, 0x0a | b]),
            r if ptr(r).is_some() => Enc::op(&[0xed, 0x08 | ptr(r)? << 4 | b]),
            r => Enc::op(&[0xed, 0x0a | pair(r)? << 4 | b]),
        };
        enc.addr24(mem.value?, mem.span);
        return Some(enc);
    }
    if m == "ldl" {
        let p = ptr(d.reg())? << 4;
        if s.memory && s.base == "sp" && s.index.is_empty() {
            let mut enc = Enc::op(&[0xed, p | 3]);
            s.offset(&mut enc, false);
            return Some(enc);
        }
        return Some(match s.reg() {
            "ix" => Enc::op(&[0xdd, p | 0x8c]),
            "iy" => Enc::op(&[0xfd, p | 0x8c]),
            "de" => Enc::op(&[0xdd, p | 0x8f]),
            "hl" => Enc::op(&[0xfd, p | 0x8f]),
            _ => {
                let mut enc = Enc::op(&[0xed, p | 0x0d]);
                enc.imm16(s.imm()?, s.span);
                enc
            }
        });
    }
    if mem.memory {
        return indirect(reg, mem, store);
    }
    if let Some(p) = ptr(d.reg()) {
        if let Some(q) = ptr(&s.base) {
            let bits = p << 6 | q << 4;
            let op = match s.index.as_str() {
                "ix" => 4,
                "iy" => 5,
                "de" => 6,
                "hl" => 14,
                "" if s.value.is_some() => 12,
                "" => 7,
                _ => return None,
            };
            let mut enc = Enc::op(&[0x6d, bits | op]);
            if op == 12 {
                s.offset(&mut enc, true);
            }
            return Some(enc);
        }
        if let Some(x) = page(s.reg()) {
            return Some(Enc::op(&[x, 0x8d | p << 4]));
        }
        let mut enc = Enc::op(&[0xed, 0x0c | p << 4]);
        enc.imm32(s.imm()?, s.span);
        return Some(enc);
    }
    let op = match (d.reg(), s.reg()) {
        ("hl", "bc") => 0x81,
        ("hl", "de") => 0xa1,
        ("de", "hl") => 0xb1,
        ("bc", "hl") => 0x91,
        ("hl", "lxpc") => 0x9f,
        ("lxpc", "hl") => 0x97,
        ("htr", "a") => 0xed40,
        ("a", "htr") => 0xed50,
        ("jk", _) => {
            let mut enc = Enc::op(&[0xa9]);
            enc.imm16(s.imm()?, s.span);
            return Some(enc);
        }
        (r, sr) if page(r).is_some() => {
            if let Some(p) = ptr(sr) {
                return Some(Enc::op(&[page(r)?, 0xcd | p << 4]));
            }
            let mut enc = Enc::op(&[if r == "bcde" { 0xa3 } else { 0xa4 }]);
            enc.disp8(s.imm()?, s.span);
            return Some(enc);
        }
        _ => return None,
    };
    Some(opcode(op))
}

fn indirect(reg: &str, mem: &Op, store: bool) -> Option<Enc> {
    let b = u8::from(store);
    let base = mem.base.as_str();
    let off = mem.index.as_str();
    if let Some(p) = ptr(base) {
        let bits = p << 4;
        let mut enc = match (reg, off) {
            ("a", "hl") => Enc::op(&[(0x8b + b) | bits]),
            ("a", "") => Enc::op(&[(0x8d + b) | bits]),
            ("hl", "bc") => Enc::op(&[0xed, bits | 6 | b]),
            ("hl", "") => Enc::op(&[(0x85 + b) | bits]),
            (r, "hl" | "") if page(r).is_some() => {
                Enc::op(&[page(r)?, bits | if off == "hl" { 0x0c } else { 0x0e } | b])
            }
            (r, "hl" | "") => {
                let group = if let Some(p) = ptr(r) {
                    p << 6 | 8
                } else {
                    pair(r)? << 6
                };
                Enc::op(&[0x6d, group | bits | u8::from(off == "hl") << 1 | b])
            }
            _ => return None,
        };
        if off.is_empty() {
            mem.offset(&mut enc, true);
        }
        return Some(enc);
    }
    if let Some(p) = ptr(reg) {
        if base == "htr" && off == "hl" && !store {
            return Some(Enc::op(&[0xed, p << 4 | 1]));
        }
        if base == "sp" && off.is_empty() {
            let mut enc = Enc::op(&[0xed, p << 4 | 4 | b]);
            mem.offset(&mut enc, false);
            return Some(enc);
        }
    }
    if base.is_empty() {
        let op = match reg {
            "bcde" => 0x83,
            "jkhl" => 0x84,
            "jk" => 0x89,
            _ => return None,
        };
        let mut enc = Enc::op(&[op | u8::from(!store) << 4]);
        enc.imm16(mem.value?, mem.span);
        return Some(enc);
    }
    if reg == "a" && off == "a" && !store {
        return Some(Enc::op(&[index_prefix(base)?, 6]));
    }
    if reg == "hl" && base == "sp" && off == "hl" && !store {
        return Some(Enc::op(&[0xed, 0xfe]));
    }
    let prefix = page(reg)?;
    let op = match (base, off) {
        ("hl", "") if mem.value.is_none() => 0x1a,
        ("ix", "") => 0xce,
        ("iy", "") => 0xde,
        ("sp", "") => 0xee,
        ("sp", "hl") => 0xfe,
        _ => return None,
    };
    let mut enc = Enc::op(&[prefix, op | b]);
    if matches!(op, 0xce | 0xde | 0xee) {
        mem.offset(&mut enc, base != "sp");
    }
    Some(enc)
}
