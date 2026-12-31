//! Integer three-operand shorthand for the instruction pairs in the
//! AC68080 PRM, pp. 4 and 103. Integer BANK does not yet implement a
//! separate result. These pairs remain valid without hardware fusion.
use super::{
    Architecture, AsmCtx, InsnRequest, M68k, Punct, Token, Variant, insn::Kind, vector_reg,
};

pub(super) fn supports(kind: Kind) -> bool {
    use Kind::*;
    matches!(
        kind,
        AddSub(_)
            | Logic(_)
            | Eor
            | Quick(_)
            | Immed(0x0600 | 0x0400 | 0x0200 | 0x0000 | 0x0a00)
            | Shift(0 | 1 | 3, _)
            | Bit(1..=3)
    )
}

pub(super) fn assemble(
    arch: &M68k,
    cx: &mut AsmCtx<'_>,
    req: &InsnRequest<'_>,
    parts: &[&[Token]],
    kind: Kind,
    size: Option<char>,
) -> Option<Vec<Variant>> {
    let [src, value, dst] = parts else {
        return None;
    };
    let from = vector_reg(cx, value)?;
    let result = vector_reg(cx, dst)?;
    let reg = vector_reg(cx, src);
    if reg.is_none() && !src.first()?.is_punct(Punct::Hash) {
        return None;
    }

    // Move the second operand into the result, then operate on it.
    // For a commutative long operation we can exchange the inputs.
    // Doing so for a byte or word would change the upper bits preserved.
    let commutes =
        size == Some('l') && matches!(kind, Kind::AddSub(0xd000) | Kind::Logic(_) | Kind::Eor);
    let (initial, operand) = if from == result {
        (None, src)
    } else if reg == Some(result) {
        if !commutes {
            cx.error(
                req.span,
                "the result would overwrite the first operand before it is read",
            );
            return None;
        }
        (None, value)
    } else if commutes && reg.is_none() && from < 8 && result < 8 {
        // In particular, ADD.L #120,D1,D2 on page 4.
        (Some(src), value)
    } else {
        (Some(value), src)
    };

    // Reuse the two-operand encoder for bank fields, immediate checks,
    // and relocations. Register and immediate operands never relax.
    let comma = *req.operands.get(src.len())?;
    let binary = |cx: &mut AsmCtx<'_>, mnemonic, input: &[Token]| {
        let mut operands = input.to_vec();
        operands.push(comma);
        operands.extend_from_slice(dst);
        let encoded = arch.assemble(
            cx,
            &InsnRequest {
                mnemonic,
                operands: &operands,
                ..*req
            },
        )?;
        let [v]: [Variant; 1] = encoded.try_into().ok()?;
        Some(v)
    };
    let mut out = Variant::default();
    if let Some(input) = initial {
        let mov = cx.interner.intern("move.l");
        out = binary(cx, mov, input)?;
    }
    // The immediate opcodes support E registers even on revisions where
    // BANK + ADD/SUB/AND/OR has the problems listed on PRM page 4.
    let immediate = match kind {
        Kind::AddSub(0xd000) => Some("addi"),
        Kind::AddSub(_) => Some("subi"),
        Kind::Logic(0xc000) => Some("andi"),
        Kind::Logic(_) => Some("ori"),
        _ => None,
    };
    let mnemonic = if let Some(op) = immediate
        && operand.first()?.is_punct(Punct::Hash)
    {
        cx.interner.intern(&format!("{op}.{}", size.unwrap_or('w')))
    } else {
        req.mnemonic
    };
    let op = binary(cx, mnemonic, operand)?;
    let offset = out.bytes.len() as u32;
    out.bytes.extend(op.bytes);
    out.fixups.extend(op.fixups.into_iter().map(|mut f| {
        f.offset += offset;
        f
    }));
    Some(vec![out])
}
