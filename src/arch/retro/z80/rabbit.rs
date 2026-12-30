//! Rabbit Semiconductor, Rabbit Family of Microprocessors Instruction
//! Reference Manual (019-0098, revision L). The Rabbit 2000 and 3000
//! share the legacy page, with additional system operations on the 3000A.

use super::super::Retro::{self, *};
use super::*;

mod r4;

pub(crate) const PRIMED: &[&str] = &[
    "a", "b", "c", "d", "e", "h", "l", "bc", "de", "hl", "jk", "bcde", "jkhl", "pw", "px", "py",
    "pz",
];

fn fixed(cpu: Retro, m: &str) -> Option<&'static [u8]> {
    Some(match m {
        "mul" => &[0xf7],
        "ipres" | "ipret" => &[0xed, 0x5d],
        "lret" => &[0xed, 0x45],
        _ if cpu == R2 => return None,
        "idet" => &[0x5b],
        "rdmode" => &[0xed, 0x7f],
        "setusr" => &[0xed, 0x6f],
        "sures" => &[0xed, 0x7d],
        "syscall" => &[0xed, 0x75],
        "ldisr" => &[0xed, 0x90],
        "lddsr" => &[0xed, 0x98],
        "lsidr" => &[0xed, 0xd0],
        "lsddr" => &[0xed, 0xd8],
        "lsir" => &[0xed, 0xf0],
        "lsdr" => &[0xed, 0xf8],
        "uma" => &[0xed, 0xc0],
        "ums" => &[0xed, 0xc8],
        _ if cpu != R4 => return None,
        "copy" => &[0xed, 0x80],
        "copyr" => &[0xed, 0x88],
        "exp" => &[0xed, 0xd9],
        "fsyscall" | "scall" => &[0xed, 0x55],
        "sysret" | "sret" => &[0xed, 0x83],
        "llret" => &[0xed, 0x8b],
        "mulu" => &[0xa7],
        _ => return None,
    })
}

fn prefix(name: &str) -> Option<u8> {
    match name {
        "altd" => Some(0x76),
        "ioi" | "ioip" => Some(0xd3),
        "ioe" | "ioep" => Some(0xdb),
        _ => None,
    }
}

pub(crate) fn is_mnemonic(cpu: Retro, m: &str) -> bool {
    matches!(m, "bool" | "ipset" | "ip" | "ljp" | "lcall" | "ldp")
        || prefix(m).is_some()
        || fixed(cpu, m).is_some()
        || (cpu == R4 && r4::extra(m))
        || (super::is_mnemonic(m)
            && !matches!(
                m,
                "daa"
                    | "halt"
                    | "di"
                    | "ei"
                    | "retn"
                    | "im"
                    | "rld"
                    | "rrd"
                    | "in"
                    | "out"
                    | "ini"
                    | "inir"
                    | "ind"
                    | "indr"
                    | "outi"
                    | "otir"
                    | "outd"
                    | "otdr"
                    | "cpi"
                    | "cpir"
                    | "cpd"
                    | "cpdr"
                    | "sll"
                    | "sli"
                    | "sl1"
            ))
}

fn reserved(name: &str) -> bool {
    is_reserved(name)
        || matches!(
            name,
            "ip" | "su"
                | "xpc"
                | "iir"
                | "eir"
                | "htr"
                | "lxpc"
                | "jk"
                | "jkhl"
                | "bcde"
                | "pw"
                | "px"
                | "py"
                | "pz"
                | "lz"
                | "lo"
                | "v"
                | "nv"
                | "gt"
                | "lt"
                | "gtu"
        )
        || name.ends_with('\'')
}

// Rabbit operands extend Z80 syntax with register offsets (including inside
// memory operands), e.g. (SP+n). A numeric value has an empty base register.
struct Op {
    base: String,
    index: String,
    value: Option<ExprRef>,
    memory: bool,
    span: Span,
}

impl Op {
    fn reg(&self) -> &str {
        if self.memory || self.value.is_some() || !self.index.is_empty() {
            ""
        } else {
            &self.base
        }
    }

    fn imm(&self) -> Option<ExprRef> {
        if self.memory || !self.base.is_empty() {
            None
        } else {
            self.value
        }
    }

    fn parse(cx: &mut AsmCtx<'_>, part: &[Token], fallback: Span) -> Option<Self> {
        let span = common::span_of(part, fallback);
        let memory = common::parenthesised(part);
        let inner = if memory {
            common::inside_parens(part)
        } else {
            part
        };
        let mut op = Op {
            base: String::new(),
            index: String::new(),
            value: None,
            memory,
            span,
        };
        if let [first, rest @ ..] = inner
            && let Some(name) = first.ident().map(|n| cx.name(n).to_ascii_lowercase())
            && reserved(&name)
        {
            op.base = name;
            if let [sign, offset @ ..] = rest {
                if !sign.is_punct(Punct::Plus) && !sign.is_punct(Punct::Minus) {
                    cx.error(span, "expected a register offset");
                    return None;
                }
                if let Some(r) = common::sole_ident(cx, offset)
                    && reserved(&r)
                {
                    if sign.is_punct(Punct::Minus) {
                        cx.error(span, "expected a positive register offset");
                        return None;
                    }
                    op.index = r;
                } else {
                    op.value = Some(common::expr_of(cx, rest, span)?);
                }
            }
        } else {
            op.value = Some(common::expr_of(cx, inner, span)?);
        }
        Some(op)
    }

    // Translate the shared subset directly. Reparsing the tokens as Z80
    // syntax could turn an unsupported register offset into a symbol.
    fn into_z80(self) -> Option<Arg> {
        if !self.index.is_empty()
            || (!self.base.is_empty() && !is_reserved(&self.base))
            || matches!(
                self.base.as_str(),
                "ixh" | "ixl" | "iyh" | "iyl" | "i" | "r"
            )
        {
            return None;
        }
        let span = self.span;
        let (name, mem, expr) = match (self.memory, self.base.is_empty(), self.value) {
            (false, true, Some(e)) => (None, None, Some(e)),
            (false, false, None) => (Some(self.base), None, None),
            (true, true, Some(e)) => (None, Some(Mem::Addr(e)), None),
            (true, false, None) => (None, Some(Mem::Reg(self.base)), None),
            (true, false, Some(e)) => (None, Some(Mem::Idx(index_prefix(&self.base)?, e)), None),
            _ => return None,
        };
        Some(Arg {
            name,
            mem,
            expr,
            span,
        })
    }

    fn offset(&self, enc: &mut Enc, signed: bool) {
        if let Some(e) = self.value {
            if signed {
                enc.disp8(e, self.span);
            } else {
                enc.addr8(e, self.span);
            }
        } else {
            enc.byte(0);
        }
    }
}

pub(crate) fn assemble(
    cpu: Retro,
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    name: &str,
) -> Option<Vec<Variant>> {
    let mut m = name;
    let mut next_mnemonic;
    let mut rest = insn.operands;
    let mut alt = false;
    let mut io = None;
    while let Some(p) = prefix(m) {
        match p {
            0x76 if !alt => alt = true,
            0xd3 | 0xdb if io.is_none() => io = Some(p),
            _ => {
                cx.error(insn.span, "conflicting Rabbit prefixes");
                return None;
            }
        }
        let Some((next, tail)) = rest.split_first() else {
            let mut enc = Enc::new();
            if alt {
                enc.byte(0x76);
            }
            if let Some(io) = io {
                enc.byte(io);
            }
            return enc.done();
        };
        let Some(n) = next.ident() else {
            return common::bad_operands(cx, insn.span, name);
        };
        next_mnemonic = cx.name(n).to_ascii_lowercase();
        m = &next_mnemonic;
        rest = tail;
    }
    if !is_mnemonic(cpu, m) {
        return common::unknown(cx, insn.mnemonic_span, cpu.identity().0, m);
    }
    let mut args = crate::cursor::Cursor::new(rest)
        .comma_slices()
        .map(|t| Op::parse(cx, t, insn.span))
        .collect::<Option<Vec<_>>>()?;
    if let Some(dst) = destination(m, &mut args)
        && dst.reg().ends_with('\'')
    {
        alt = true;
        dst.base.pop();
    }
    if (io.is_some() && !io_applies(m, &args)) || (alt && !alternate_applies(cx, m, &args)) {
        return common::bad_operands(cx, insn.span, m);
    }
    // These transfers have dedicated opcodes. The manual explicitly
    // equates ALTD LD DE,BC and LD DE',BC (page 28).
    if alt && let ("ld", [d, s]) = (m, args.as_slice()) {
        if let Some(i) = position(&["bc", "de", "hl"], d.reg())
            && matches!(s.reg(), "bc" | "de")
        {
            return Enc::op(&[0xed, 0x41 | i << 4 | u8::from(s.reg() == "bc") << 3]).done();
        }
        if d.reg() == "e" && s.reg() == "e" {
            // ALTD suppresses the special IDET behavior of 5B (page 83).
            return Enc::op(&[0x76, 0x5b]).done();
        }
    }
    let mut result = encode_rabbit(cpu, cx, insn, m, args)?;
    if alt || io.is_some() {
        let len = u32::from(alt) + u32::from(io.is_some());
        for v in &mut result {
            for f in &mut v.fixups {
                f.offset += len;
            }
            v.bytes
                .splice(..0, alt.then_some(0x76).into_iter().chain(io));
        }
    }
    Some(result)
}

// A prime selects a destination. ALTD can also redirect flag results, but
// that does not allow a primed input register in BIT, CP or TEST.
fn destination<'a>(m: &str, args: &'a mut [Op]) -> Option<&'a mut Op> {
    match m {
        "ex" => args.last_mut().filter(|a| a.reg() == "hl'"),
        "set" | "res" => args.get_mut(1),
        "ld" | "ldl" | "ldf" | "pop" | "inc" | "dec" | "bool" | "neg" | "sbox" | "ibox" | "clr" => {
            args.first_mut()
        }
        _ if ALU.contains(&m) && m != "cp" && args.len() == 2 => args.first_mut(),
        _ if ROT.contains(&m) => args.last_mut(),
        _ => None,
    }
}

// The I/O prefixes redirect a data access. Indirect control transfers,
// stack-relative operations and accesses through physical pointers do not
// transfer through that bus.
fn io_applies(m: &str, args: &[Op]) -> bool {
    if matches!(
        m,
        "ldi"
            | "ldir"
            | "ldd"
            | "lddr"
            | "ldisr"
            | "lddsr"
            | "lsidr"
            | "lsddr"
            | "lsir"
            | "lsdr"
            | "cbm"
    ) {
        return true;
    }
    let memory_op = m == "ld"
        || ALU.contains(&m)
        || ROT.contains(&m)
        || matches!(m, "inc" | "dec" | "bit" | "set" | "res");
    memory_op
        && args
            .iter()
            .any(|a| a.memory && matches!(a.base.as_str(), "" | "hl" | "bc" | "de" | "ix" | "iy"))
}

// ALTD may redirect the result, the flags or both. In particular, ADD
// IX,ss and ADD SP,d have an alternate carry even though IX and SP have
// no alternate register. See the F/R/SP columns in chapter 3.
fn alternate_applies(cx: &AsmCtx<'_>, m: &str, args: &[Op]) -> bool {
    let first = args.first().map_or("", Op::reg);
    if ALU.contains(&m) {
        return true;
    }
    if ACC_OPS.contains(&m) {
        return args.is_empty();
    }
    if ROT.contains(&m) {
        // The whole-byte rotates have no alternate result (pp 312, 328).
        return !matches!(args, [n, _] if n.imm().and_then(|e| cx.constant(e)) == Some(8));
    }
    match m {
        "ld" if r4::ptr(first).is_some() => {
            matches!(args, [_, src] if r4::ptr(&src.base).is_some() && (src.memory || src.value.is_none()))
        }
        "ld" | "ldl" | "ldf" | "pop" => first == "af" || PRIMED.contains(&first),
        "ex" => args.last().is_some_and(|a| a.reg() == "hl"),
        "inc" | "dec" => !matches!(first, "ix" | "iy" | "sp"),
        "set" | "res" => args.last().is_some_and(|a| !a.memory),
        "bit" | "neg" | "test" | "sbox" | "ibox" | "clr" | "bool" | "idet" | "djnz" | "dwjnz"
        | "fsyscall" | "scall" => true,
        _ => false,
    }
}

fn index_page(name: &str) -> Option<u8> {
    if name == "hl" {
        Some(PREFIX_ED)
    } else {
        index_prefix(name)
    }
}

fn encode_rabbit(
    cpu: Retro,
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    m: &str,
    ops: Vec<Op>,
) -> Option<Vec<Variant>> {
    let args = ops.as_slice();
    let span = insn.span;
    let bad = |cx: &mut AsmCtx<'_>| common::bad_operands(cx, span, m);
    if let Some(bytes) = fixed(cpu, m) {
        if !args.is_empty() {
            return bad(cx);
        }
        return Enc::op(bytes).done();
    }
    if cpu == R4 {
        if m == "sjp"
            && let [a] = args
            && let Some(target) = a.imm()
        {
            return Some(r4::smart_jump(target, a.span));
        }
        if let Some(enc) = r4::encode(cx, m, args) {
            return enc.done();
        }
        if r4::extra(m) {
            return bad(cx);
        }
    }
    let first = args.first().map_or("", Op::reg);
    let last = args.last().map_or("", Op::reg);
    match (m, args) {
        ("ljp" | "lcall", _) => return long_jump(cx, insn, m, args),
        ("ipset" | "ip", [a]) => {
            let Some(n @ 0..=3) = a.imm().and_then(|e| cx.constant(e)) else {
                cx.error(a.span, "expected an interrupt priority from 0 to 3");
                return None;
            };
            return Enc::op(&[0xed, [0x46, 0x56, 0x4e, 0x5e][n as usize]]).done();
        }
        ("push" | "pop", [_]) if matches!(first, "ip" | "su") => {
            if first == "su" && cpu == R2 {
                return bad(cx);
            }
            let op = if first == "ip" { 0x76 } else { 0x66 };
            return Enc::op(&[0xed, op | u8::from(m == "pop") << 3]).done();
        }
        ("add", [_, src]) if first == "sp" => {
            let Some(e) = src.imm() else {
                return bad(cx);
            };
            let mut enc = Enc::op(&[0x27]);
            enc.disp8(e, src.span);
            return enc.done();
        }
        ("rl", [_]) if first == "de" => return Enc::op(&[0xf3]).done(),
        ("rr", [_]) if first == "de" => return Enc::op(&[0xfb]).done(),
        ("bool" | "rr", [_]) | ("and" | "or", [_, _]) if index_page(first).is_some() => {
            let op = match m {
                "bool" => 0xcc,
                "rr" => 0xfc,
                "and" if last == "de" => 0xdc,
                "or" if last == "de" => 0xec,
                _ => return bad(cx),
            };
            let mut enc = Enc::new();
            if let Some(p) = index_prefix(first) {
                enc.byte(p);
            }
            enc.byte(op);
            return enc.done();
        }
        ("ex", [d, _])
            if last == "hl"
                && d.memory
                && d.base == "sp"
                && d.value.is_none()
                && d.index.is_empty() =>
        {
            return Enc::op(&[0xed, 0x54]).done();
        }
        ("ex", [_, _]) if first == "de'" && last == "hl" => return Enc::op(&[0xe3]).done(),
        ("ld", [d, s]) => {
            if let Some(op) = match (first, last) {
                ("eir", "a") => Some(0x47),
                ("iir", "a") => Some(0x4f),
                ("a", "eir") => Some(0x57),
                ("a", "iir") => Some(0x5f),
                ("xpc", "a") => Some(0x67),
                ("a", "xpc") => Some(0x77),
                _ => None,
            } {
                return Enc::op(&[0xed, op]).done();
            }
            if let Some(p) = index_prefix(last)
                && first == "hl"
            {
                return Enc::op(&[p, 0x7c]).done();
            }
            if let Some(p) = index_prefix(first)
                && last == "hl"
            {
                return Enc::op(&[p, 0x7d]).done();
            }
            for (mem, reg, store) in [(s, first, false), (d, last, true)] {
                if !mem.memory || !mem.index.is_empty() {
                    continue;
                }
                if mem.base == "sp" && index_page(reg).is_some() {
                    let mut enc = Enc::new();
                    if let Some(p) = index_prefix(reg) {
                        enc.byte(p);
                    }
                    enc.byte(if store { 0xd4 } else { 0xc4 });
                    mem.offset(&mut enc, false);
                    return enc.done();
                }
                if reg == "hl" && matches!(mem.base.as_str(), "hl" | "ix" | "iy") {
                    let mut enc = Enc::new();
                    match mem.base.as_str() {
                        "hl" => enc.byte(0xdd),
                        "iy" => enc.byte(0xfd),
                        _ => {}
                    }
                    enc.byte(if store { 0xf4 } else { 0xe4 });
                    mem.offset(&mut enc, true);
                    return enc.done();
                }
            }
        }
        ("ldp", [d, s]) => {
            let (mem, reg, op) = if d.memory {
                (d, last, 0x64)
            } else {
                (s, first, 0x6c)
            };
            if !mem.memory || !mem.index.is_empty() {
                return bad(cx);
            }
            if let Some(p) = index_page(&mem.base)
                && mem.value.is_none()
                && reg == "hl"
            {
                return Enc::op(&[p, op]).done();
            }
            if let Some(p) = index_page(reg)
                && mem.base.is_empty()
                && let Some(e) = mem.value
            {
                let mut enc = Enc::op(&[p, op | 1]);
                enc.imm16(e, mem.span);
                return enc.done();
            }
            return bad(cx);
        }
        ("jp", [_, target]) if matches!(first, "lz" | "lo" | "v" | "nv") => {
            let Some(e) = target.imm() else {
                return bad(cx);
            };
            let mut enc = Enc::op(&[if matches!(first, "lz" | "nv") {
                0xe2
            } else {
                0xea
            }]);
            enc.imm16(e, target.span);
            return enc.done();
        }
        ("ret", [_]) if matches!(first, "lz" | "lo" | "v" | "nv") => {
            return Enc::op(&[if matches!(first, "lz" | "nv") {
                0xe0
            } else {
                0xe8
            }])
            .done();
        }
        ("call", [_, _]) => return bad(cx),
        ("rst", [a]) if matches!(a.imm().and_then(|e| cx.constant(e)), Some(0 | 8 | 48)) => {
            return bad(cx);
        }
        _ => {}
    }
    if let Some(op) = nullary(m) {
        // A leading ALTD or I/O prefix leaves the mnemonic in insn.operands.
        return if args.is_empty() {
            op.encode()
        } else {
            bad(cx)
        };
    }
    let Some(args) = ops
        .into_iter()
        .map(Op::into_z80)
        .collect::<Option<Vec<_>>>()
    else {
        return bad(cx);
    };
    let mut result = super::encode(cx, insn, m, &args, false)?;
    if cpu == R4 {
        for v in &mut result {
            if r4::moved(v.bytes[0]) {
                v.bytes.insert(0, 0x7f);
                for f in &mut v.fixups {
                    f.offset += 1;
                }
            }
        }
    }
    Some(result)
}

// The manual writes page,address. A single packed address is convenient for
// labels and is also the form accepted by vasm.
fn long_jump(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    m: &str,
    args: &[Op],
) -> Option<Vec<Variant>> {
    let mut enc = Enc::op(&[if m == "ljp" { 0xc7 } else { 0xcf }]);
    match args {
        [target] if target.imm().is_some() => enc.addr24(target.imm()?, target.span),
        [page, addr] if page.imm().is_some() && addr.imm().is_some() => {
            enc.imm16(addr.imm()?, addr.span);
            enc.addr8(page.imm()?, page.span);
        }
        _ => return common::bad_operands(cx, insn.span, m),
    }
    enc.done()
}
