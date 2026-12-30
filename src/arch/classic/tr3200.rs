//! Trillek TR3200 v0.4.2. The NP/P1/P2/P3 field diagrams define the
//! register positions. Some older examples still show packed low nibbles.
use super::*;

const GROUPS: &[(usize, u8, &[&str])] = &[
    (0, 0, &["sleep", "ret", "rfi"]),
    (
        1,
        0x20,
        &[
            "xchgb", "xchgw", "getpc", "pop", "push", "jmp", "call", "rjmp", "rcall", "int",
        ],
    ),
    (
        2,
        0x40,
        &[
            "mov", "swp", "not", "sigxb", "sigxw", "load", "loadw", "loadb", "store", "storew",
            "storeb", "jmp", "call",
        ],
    ),
    (
        2,
        0x70,
        &[
            "ifeq", "ifneq", "ifl", "ifsl", "ifle", "ifsle", "ifg", "ifsg", "ifge", "ifsge",
            "ifbits", "ifclear",
        ],
    ),
    (
        3,
        0x80,
        &[
            "and", "or", "xor", "bitc", "add", "addc", "sub", "subb", "rsb", "rsbb", "lls", "lrs",
            "ars", "rotl", "rotr", "mul", "smul", "div", "sdiv", "load", "loadw", "loadb", "store",
            "storew", "storeb",
        ],
    ),
];

fn register(cx: &AsmCtx<'_>, arg: &[Token]) -> Option<u32> {
    let [p, name] = arg else { return None };
    if !p.is_punct(Punct::Percent) {
        return None;
    }
    let n = cx.name(name.ident()?).to_ascii_lowercase();
    Some(match n.as_str() {
        "y" => 11,
        "bp" => 12,
        "sp" => 13,
        "ia" => 14,
        "flags" => 15,
        _ => reg_num(&n, 15)? as u32,
    })
}

fn instruction(word: u32) -> Variant {
    Variant::new(word.to_le_bytes().to_vec())
}

pub(super) fn encode(cx: &mut AsmCtx<'_>, i: &InsnRequest<'_>, m: &str) -> Encoding {
    let mut args = operands(i.operands);
    let Some(op) = GROUPS
        .iter()
        .filter(|g| g.0 == args.len())
        .find_map(|(_, base, names)| {
            names
                .iter()
                .position(|&s| s == m)
                .map(|idx| base + idx as u8)
        })
    else {
        return bad_operands(cx, i.span, m);
    };
    let mut word = (op as u32) << 24;
    if args.is_empty() {
        return Some(vec![instruction(word)]);
    }
    // STORE lists its data register last, but still encodes it as Rd.
    if matches!(op,0x48..=0x4a | 0x96..=0x98) {
        args.rotate_right(1);
    }
    let (&rn, regs) = args.split_last()?;
    for (arg, shift) in regs.iter().zip([18, 14]) {
        let Some(r) = register(cx, arg) else {
            return bad_operands(cx, i.span, m);
        };
        word |= r << shift;
    }
    if let Some(r) = register(cx, rn) {
        return Some(vec![instruction(word | r)]);
    }
    if matches!(op, 0x20..=0x24 | 0x41) || rn.first().is_some_and(|t| t.is_punct(Punct::Percent)) {
        return bad_operands(cx, i.span, m);
    }
    let value = expr_of(cx, rn, i.span)?;
    let span = span_of(rn, i.span);
    let relative = matches!(op, 0x27 | 0x28);
    let jump = matches!(op, 0x25..=0x28 | 0x4b | 0x4c);
    let kind = if relative {
        FixupKind::pcrel(4, 4)
    } else {
        FixupKind::data(4)
    };
    let mut short = instruction(word | (1 << 23));
    let mut long = instruction(word | (3 << 22));
    // Only inline jump literals are measured in words. The extended
    // encoding consumes four additional bytes before reading PC.
    let inline = kind.signed().scatter(match (jump, args.len()) {
        (true, 1) => |w, v| w | ((v as u64 >> 2) & 0x3fffff),
        (true, _) => |w, v| w | ((v as u64 >> 2) & 0x3ffff),
        (_, 1) => |w, v| w | (v as u64 & 0x3fffff),
        (_, 2) => |w, v| w | (v as u64 & 0x3ffff),
        _ => |w, v| w | (v as u64 & 0x3fff),
    });
    let scale = if jump { 2 } else { 0 };
    let bits = 26 - 4 * args.len() as u8 + scale;
    field(
        &mut short,
        0,
        value,
        inline.with_field(bits, 1 << scale),
        span,
    );
    append(&mut long, value, kind.with_field(32, 1 << scale), span);
    Some(vec![short, long])
}
