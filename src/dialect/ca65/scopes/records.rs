//! ca65 structures and unions. A declaration defines absolute offsets.
//! Only a .tag outside a declaration reserves space in the active section.

use super::Scopes;
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::intern::Name;
use crate::lexer::{Dialect, Punct, TokKind, Token};
use crate::parser::{Body, LabelDef, Statement};
use crate::source::Span;

pub(super) struct Record {
    pub(super) directive: &'static str,
    pub(super) span: Span,
    /// Anonymous declarations use their parent's namespace.
    pub(super) prefix: Option<String>,
    /// A member preceding a nested .struct or .union.
    field: Option<Name>,
    /// .org can change the offset independently of the number of bytes.
    offset: i64,
    size: i64,
}

impl Record {
    fn add(&mut self, n: i64) -> Option<()> {
        if self.directive == ".union" {
            self.size = self.size.max(n);
        } else {
            self.offset = self.offset.checked_add(n)?;
            self.size = self.size.checked_add(n)?;
        }
        Some(())
    }
}

impl Scopes {
    /// A member may be indented like an instruction or start in the label
    /// column. Read the original tokens in either case, keeping the ordinary
    /// conditional machinery in charge of statement execution.
    pub(super) fn record_statement(&mut self, asm: &mut Assembler, stmt: &mut Statement) -> bool {
        let directive = match stmt.body {
            Some(Body::Directive { name, .. }) => asm.interner.get(name),
            _ => "",
        };
        if self.records.is_empty() {
            if !matches!(directive, ".struct" | ".union" | ".endstruct" | ".endunion") {
                return false;
            }
        } else if crate::dialect::is_conditional(
            Dialect::EightBit,
            directive.trim_start_matches('.'),
        ) || directive == ".include"
        {
            return false;
        }
        self.sizes(asm, stmt);
        self.member(asm, &stmt.toks, stmt.span);
        stmt.labels.clear();
        stmt.body = None;
        true
    }

    fn member(&mut self, asm: &mut Assembler, toks: &[Token], span: Span) {
        let (field, rest) = match toks {
            [t, rest @ ..]
                if t.ident()
                    .is_some_and(|n| !asm.interner.get(n).starts_with('.')) =>
            {
                (t.ident(), rest)
            }
            _ => (None, toks),
        };
        let Some((directive, args)) = rest.split_first() else {
            asm.diags
                .error(span, "expected a storage allocator for the field");
            return;
        };
        let op = directive
            .ident()
            .map(|n| asm.interner.get(n).to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(op.as_str(), ".endstruct" | ".endunion") {
            if field.is_some() || !args.is_empty() {
                asm.diags
                    .error(span, "unexpected tokens at the end of a declaration");
            }
            let expected = if op == ".endstruct" {
                ".struct"
            } else {
                ".union"
            };
            if self.records.last().is_none_or(|r| r.directive != expected) {
                asm.diags.error(span, format!("no open `{expected}`"));
                return;
            }
            let item = self.records.pop().unwrap();
            if let Some(prefix) = item.prefix {
                let path = prefix.trim_end_matches("::");
                self.types.insert(path.to_owned(), item.size);
                self.sizes
                    .insert(path.to_owned(), TokKind::Int(item.size as u64));
            }
            self.advance(asm, item.field, item.size, span);
            return;
        }
        let offset = self.records.last().map_or(0, |r| r.offset);
        let field = if let Some(name) = field {
            let text = asm.interner.get(name);
            if self.records.is_empty() || text.contains("::") || text.starts_with('@') {
                asm.diags.error(span, "invalid field name");
                return;
            }
            let name = asm.interner.intern(&format!("{}{text}", self.prefix()));
            if asm
                .symbols
                .lookup(name)
                .is_some_and(|id| asm.symbols.get(id).is_defined())
            {
                asm.diags.error(
                    span,
                    format!("duplicate field `{}`", asm.interner.get(name)),
                );
                return;
            }
            let e = asm.exprs.int(offset as u64, span);
            asm.set_symbol(name, e, span);
            Some(name)
        } else {
            None
        };
        if matches!(op.as_str(), ".struct" | ".union") {
            let prefix = match args {
                [] => None,
                [t] if t.ident().is_some() => {
                    let text = asm.interner.get(t.ident().unwrap());
                    if text.contains("::") || text.starts_with('@') {
                        asm.diags.error(span, "expected an unqualified type name");
                        return;
                    }
                    let path = format!("{}{text}", self.prefix());
                    if !self.known.insert(path.clone()) {
                        asm.diags.error(span, format!("duplicate scope `{text}`"));
                    }
                    Some(format!("{path}::"))
                }
                _ => {
                    asm.diags.error(span, "expected a single type name");
                    return;
                }
            };
            self.records.push(Record {
                directive: if op == ".struct" { ".struct" } else { ".union" },
                span,
                offset: if prefix.is_some() { 0 } else { offset },
                prefix,
                field,
                size: 0,
            });
            return;
        }
        let size = match op.as_str() {
            ".org" => {
                let Some(value) = self.constant(asm, args, span) else {
                    return;
                };
                if let Some(record) = self.records.last_mut() {
                    record.offset = value;
                } else {
                    asm.diags.error(span, "invalid start of a declaration");
                    return;
                }
                0
            }
            ".tag" => {
                let Some(n) = self.tag_size(asm, args, true, span) else {
                    return;
                };
                n
            }
            _ => {
                let unit = match op.as_str() {
                    ".byte" | ".res" => 1,
                    ".word" | ".addr" | ".dbyt" | ".dbyte" => 2,
                    ".faraddr" => 3,
                    ".dword" => 4,
                    _ => {
                        asm.diags
                            .error(span, "invalid storage allocator in struct or union");
                        return;
                    }
                };
                if op == ".res" && args.is_empty() {
                    asm.diags.error(span, "missing field size after `.res`");
                    return;
                }
                let Some(n) = self.multiple(asm, unit, args, span) else {
                    return;
                };
                n
            }
        };
        self.advance(asm, field, size, span);
    }

    fn advance(&mut self, asm: &mut Assembler, field: Option<Name>, size: i64, span: Span) {
        if let Some(name) = field {
            self.sizes
                .insert(asm.interner.get(name).to_owned(), TokKind::Int(size as u64));
        }
        if let Some(parent) = self.records.last_mut()
            && parent.add(size).is_none()
        {
            asm.diags.error(span, "structure size or offset overflow");
        }
    }

    fn constant(&self, asm: &mut Assembler, args: &[Token], span: Span) -> Option<i64> {
        if args.is_empty() {
            asm.diags.error(span, "expected a constant expression");
            return None;
        }
        let mut tokens = args.to_vec();
        for t in &mut tokens {
            if let Some(name) = t.ident() {
                t.kind = TokKind::Ident(self.definition(asm, name, t.span));
            }
        }
        let mut cur = Cursor::new(&tokens);
        let e = asm.parse_expr(&mut cur)?;
        asm.expect_end(&mut cur);
        asm.eval_absolute(e, "a structure offset or repeat count")
    }

    fn multiple(&self, asm: &mut Assembler, unit: i64, args: &[Token], span: Span) -> Option<i64> {
        if args.is_empty() {
            return Some(unit);
        }
        let n = self.constant(asm, args, span)?;
        if n < 1 {
            asm.diags
                .error(span, "field or instance count must be positive");
            return None;
        }
        unit.checked_mul(n).or_else(|| {
            asm.diags.error(span, "structure size overflow");
            None
        })
    }

    fn tag_size(
        &self,
        asm: &mut Assembler,
        args: &[Token],
        member: bool,
        span: Span,
    ) -> Option<i64> {
        let [token, tail @ ..] = args else {
            asm.diags.error(span, "missing type after `.tag`");
            return None;
        };
        let Some(name) = token.ident() else {
            asm.diags.error(span, "expected a type name after `.tag`");
            return None;
        };
        let raw = asm.interner.get(name);
        let value = if let Some(global) = raw.strip_prefix("::") {
            self.types.get(global)
        } else {
            self.prefixes()
                .find_map(|prefix| self.types.get(&format!("{prefix}{raw}")))
        };
        let Some(&size) = value else {
            asm.diags
                .error(span, format!("unknown struct or union `{raw}`"));
            return None;
        };
        // ca65 puts a comma before the count on an instance declaration
        // and omits it on a member declaration.
        let count = match tail {
            [] => tail,
            _ if member => tail,
            [comma, n @ ..] if comma.is_punct(Punct::Comma) && !n.is_empty() => n,
            _ => {
                asm.diags
                    .error(span, "expected `, count` after the type name");
                return None;
            }
        };
        self.multiple(asm, size, count, span)
    }

    pub(super) fn allocate_tag(&mut self, asm: &mut Assembler, stmt: &mut Statement) {
        let Some(size) = self.tag_size(asm, stmt.arg_cursor().rest(), false, stmt.span) else {
            stmt.body = None;
            return;
        };
        let kind = TokKind::Int(size as u64);
        for label in &stmt.labels {
            if let LabelDef::Named(name, _) = label {
                self.sizes.insert(asm.interner.get(*name).to_owned(), kind);
            }
        }
        // Use the normal space directive for both initialized and BSS data.
        stmt.body = Some(Body::Directive {
            name: asm.interner.intern(".space"),
            span: stmt.span,
        });
        stmt.toks.truncate(stmt.args);
        stmt.toks.push(Token {
            kind,
            span: stmt.span,
            preceded_by_space: true,
        });
    }
}
