//! GNU as .cfi_escape fields. Constants can be packed immediately.
//! A symbol, a directional label or a distance still subject to branch
//! relaxation needs a fixup in the final frame section.

use super::{Assembler, Blob, Cursor, ExprRef, Insn, Punct};
use crate::section::{FixupKind, LinkValue};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Encoding {
    Fixed(u8),
    Leb { signed: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Escape {
    Bytes(Vec<u8>),
    Field { encoding: Encoding, expr: ExprRef },
}

impl Assembler {
    /// The prefix only selects an encoding. Leave the parentheses
    /// in the expression, so data4(name)+8 has the usual meaning.
    fn escape_encoding(&mut self, cur: &mut Cursor<'_>) -> Option<Encoding> {
        let Some(id) = cur
            .peek()
            .ident()
            .filter(|_| cur.nth(1).is_punct(Punct::LParen))
        else {
            return Some(Encoding::Fixed(1));
        };
        let span = cur.advance().span;
        let name = self.interner.get(id);
        let ptr = self.target().gas_address_bytes();
        let size = match name {
            "sleb128" | "uleb128" => {
                return Some(Encoding::Leb {
                    signed: name == "sleb128",
                });
            }
            "data2" => 2,
            "data4" => 4,
            "data8" => 8,
            "addr" => ptr,
            _ => {
                self.diags
                    .error(span, format!("unknown .cfi_escape field `{name}`"));
                return None;
            }
        };
        if size > ptr && size > 2 {
            self.diags.error(
                span,
                format!("`{name}` requires an address size of at least {size} bytes"),
            );
            return None;
        }
        Some(Encoding::Fixed(size))
    }

    fn escape_field(
        &mut self,
        cur: &mut Cursor<'_>,
        bytes: &mut Vec<u8>,
        fields: &mut Vec<Escape>,
    ) -> Option<()> {
        let encoding = self.escape_encoding(cur)?;
        if let Encoding::Leb { signed } = encoding
            && let Some((bits, negative)) = self.leb_literal_bits(cur, signed, true)
        {
            Self::append_leb_constant(bytes, bits, negative, signed);
            return Some(());
        }
        let expr = self.parse_expr(cur)?;
        let modifier = self.find_modifier(expr);
        if let Some(name) = modifier
            && matches!(encoding, Encoding::Leb { .. })
        {
            self.diags.error(
                self.exprs.span(expr),
                format!(
                    "relocation modifier `{}` is not valid in a LEB128 field",
                    self.interner.get(name)
                ),
            );
            return None;
        }
        if modifier.is_none()
            && let Some(v) = self.eval_ref(expr).ok().and_then(|v| v.as_abs())
        {
            match encoding {
                Encoding::Fixed(size) => {
                    if !self.abs_kind(size).fits(v as i128) {
                        self.diags.error(
                            self.exprs.span(expr),
                            format!("value {v} does not fit in {size} byte(s)"),
                        );
                        return None;
                    }
                    bytes.extend_from_slice(&self.target().endian().bytes(v as u64, size.into()));
                }
                Encoding::Leb { signed } => {
                    let value = if signed {
                        self.signed_leb_value(expr, v)
                    } else {
                        i128::from(v as u64)
                    };
                    Self::append_leb_constant(bytes, value as u128, value < 0, signed);
                }
            }
        } else {
            if !bytes.is_empty() {
                fields.push(Escape::Bytes(std::mem::take(bytes)));
            }
            fields.push(Escape::Field { encoding, expr });
        }
        Some(())
    }

    pub(super) fn cfi_escape(&mut self, cur: &mut Cursor<'_>) -> Option<Insn> {
        let mut fields = Vec::new();
        let mut bytes = Vec::new();
        loop {
            self.escape_field(cur, &mut bytes, &mut fields)?;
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
                Escape::Field {
                    encoding: Encoding::Fixed(size),
                    expr,
                } => b.fixup(size, expr, self.abs_kind(size)),
                Escape::Field {
                    encoding: Encoding::Leb { signed },
                    expr,
                } => {
                    let Some(n) = self.eval_absolute_quiet(expr) else {
                        self.diags.error(
                            self.exprs.span(expr),
                            ".cfi_escape LEB128 operand must be an absolute value",
                        );
                        continue;
                    };
                    // The length must be known before finishing the FDE.
                    // Leave a relocation site for targets where the final
                    // distance also depends on the linker's relaxation.
                    b.fixup(
                        0,
                        expr,
                        FixupKind::data(0).link(LinkValue::EncodedLeb { signed }),
                    );
                    if signed {
                        b.sleb(n);
                    } else {
                        b.uleb(n as u64);
                    }
                }
            }
        }
    }
}
