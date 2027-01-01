//! GNU as .cfi_escape fields. Constants can be packed immediately.
//! A symbol, a directional label or a distance still subject to branch
//! relaxation needs a fixup in the final frame section.

use super::{Assembler, Blob, Cursor, ExprRef, Insn, Punct};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Escape {
    Bytes(Vec<u8>),
    Field { size: u8, expr: ExprRef },
}

impl Assembler {
    pub(super) fn cfi_escape(&mut self, cur: &mut Cursor<'_>) -> Option<Insn> {
        let ptr = self.target().pointer_bytes(&self.target().initial_state());
        let mut fields = Vec::new();
        let mut bytes = Vec::new();
        loop {
            // The prefix only selects a width. Leave the parentheses
            // in the expression, so data4(name)+8 has the usual meaning.
            let mut size = 1;
            if let Some(id) = cur.peek().ident()
                && cur.nth(1).is_punct(Punct::LParen)
            {
                let name = self.interner.get(id);
                size = match name {
                    "data2" => 2,
                    "data4" => 4,
                    "data8" => 8,
                    "addr" => ptr,
                    _ => {
                        self.diags.error(
                            cur.peek().span,
                            format!("unknown .cfi_escape field `{name}`"),
                        );
                        return None;
                    }
                };
                if size > ptr && size > 2 {
                    self.diags.error(
                        cur.peek().span,
                        format!("`{name}` requires an address size of at least {size} bytes"),
                    );
                    return None;
                }
                cur.advance();
            }
            let expr = self.parse_expr(cur)?;
            if self.find_modifier(expr).is_none()
                && let Some(v) = self.eval_ref(expr).ok().and_then(|v| v.as_abs())
            {
                if !self.abs_kind(size).fits(v as i128) {
                    self.diags.error(
                        self.exprs.span(expr),
                        format!("value {v} does not fit in {size} byte(s)"),
                    );
                    return None;
                }
                bytes.extend_from_slice(&self.target().endian().bytes(v as u64, size.into()));
            } else {
                if !bytes.is_empty() {
                    fields.push(Escape::Bytes(std::mem::take(&mut bytes)));
                }
                fields.push(Escape::Field { size, expr });
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        if !bytes.is_empty() {
            fields.push(Escape::Bytes(bytes));
        }
        Some(Insn::Escape(fields))
    }

    pub(super) fn write_escape(&mut self, b: &mut Blob, fields: &[Escape]) {
        for field in fields {
            match *field {
                Escape::Bytes(ref bytes) => b.bytes.extend_from_slice(bytes),
                Escape::Field { size, expr } => b.fixup(size, expr, self.abs_kind(size)),
            }
        }
    }
}
