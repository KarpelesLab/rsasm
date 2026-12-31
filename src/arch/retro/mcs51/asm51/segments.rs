//! Absolute ASM51 segments. Only CSEG contributes bytes to the output.
//! DS and DBIT in RAM segments advance independent address counters.

use std::collections::HashMap;

use super::AddressSpace;
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::dialect;
use crate::expr::ExprKind;
use crate::lexer::{Dialect, Punct, TokKind};
use crate::parser::{Body, Statement};
use crate::section::SectionId;
use crate::source::Span;
use crate::symbol::{SymbolId, SymbolValue};

#[derive(Default)]
pub(super) struct Segments {
    /// None selects the ordinary code section and its layout machinery.
    active: Option<AddressSpace>,
    counters: HashMap<AddressSpace, u32>,
    code: Option<(SectionId, Span)>,
}

impl Segments {
    fn location(&self) -> Option<(AddressSpace, u32)> {
        let space = self.active?;
        Some((space, self.counters.get(&space).copied().unwrap_or(0)))
    }
}

fn segment(name: &str) -> Option<AddressSpace> {
    Some(match name {
        "cseg" => AddressSpace::Code,
        "dseg" => AddressSpace::Data,
        "iseg" => AddressSpace::Idata,
        "xseg" => AddressSpace::Xdata,
        "bseg" => AddressSpace::Bit,
        _ => return None,
    })
}

pub(in crate::arch::retro::mcs51) fn keyword(name: &str) -> bool {
    matches!(name, "using" | "dbit") || segment(name).is_some()
}

impl Assembler {
    /// A RAM label is a typed absolute address, including when it appears
    /// on a macro invocation. It does not mark the current code offset.
    pub(crate) fn asm51_memory_label(&mut self, id: SymbolId, span: Span) -> bool {
        let Some((space, pc)) = self.asm51.segments.location() else {
            return false;
        };
        if i64::from(pc) > space.limit() {
            self.diags
                .error(span, format!("{} label is out of range", space.name()));
        }
        self.asm51_bind_address(id, space, pc, span);
        true
    }

    fn asm51_bind_address(&mut self, id: SymbolId, space: AddressSpace, pc: u32, span: Span) {
        let expr = self.exprs.int(u64::from(pc), span);
        self.asm51.types.insert(expr, space);
        let sym = self.symbols.get_mut(id);
        sym.value = SymbolValue::Expr(expr);
        sym.redefinable = false;
        sym.def_span = span;
        self.symbols.mark_defined(id);
    }

    /// Bind the location before evaluating counts and conditionals, which
    /// run too early to use an ordinary code-section location label.
    pub(crate) fn asm51_location(&mut self, stmt: &mut Statement) {
        let Some((space, pc)) = self.asm51.segments.location() else {
            return;
        };
        for i in stmt.args..stmt.toks.len() {
            let t = stmt.toks[i];
            let unary = i == stmt.args
                || matches!(
                    stmt.toks[i-1].kind,
                    TokKind::Punct(p) if !matches!(p, Punct::RParen | Punct::RBracket)
                );
            if !t.is_punct(Punct::Dollar) && !(unary && t.is_punct(Punct::Star)) {
                continue;
            }
            let name = self
                .interner
                .intern(&format!(".L\0asm51.{}.{pc}", space.name()));
            if self.symbols.lookup(name).is_none() {
                let id = self.symbols.intern(name, t.span);
                // Unlike a label, the current counter can point one past
                // the segment for a length such as `size EQU $-buffer`.
                self.asm51_bind_address(id, space, pc, t.span);
            }
            stmt.toks[i].kind = TokKind::Ident(name);
        }
    }

    pub(crate) fn asm51_segment(&mut self, stmt: &Statement) -> bool {
        let word = match stmt.body {
            Some(Body::Insn { mnemonic: name, .. } | Body::Directive { name, .. }) => {
                self.interner.get(name).trim_start_matches('.')
            }
            Some(Body::SetLocation { .. }) => "org",
            _ => return false,
        };
        let mut cur = stmt.arg_cursor();
        // A program need not spell out its initial CSEG. The same
        // address-space checks apply to plain ORG and emitted bytes.
        if self.asm51.segments.active.is_none()
            && self.cur == SectionId(0)
            && !self.asm51.predefined(stmt.span)
        {
            self.asm51.segments.code = Some((self.cur, stmt.span));
            if word == "org" && !self.options.relocatable {
                self.asm51_origin(AddressSpace::Code, &mut cur, stmt.span);
                return true;
            }
        }
        if let Some(space) = segment(word) {
            if cur.is_empty() {
                self.asm51_select(space, None, stmt.span);
            } else if cur
                .peek()
                .ident()
                .is_some_and(|n| self.interner.get(n).eq_ignore_ascii_case("at"))
            {
                cur.advance();
                self.asm51_origin(space, &mut cur, stmt.span);
            } else {
                self.diags.error(
                    cur.peek().span,
                    "expected AT and an absolute segment address",
                );
            }
            return true;
        }
        if word == "dbit" && self.asm51.segments.active != Some(AddressSpace::Bit) {
            self.diags.error(stmt.span, "DBIT requires BSEG");
            return true;
        }
        let Some((space, pc)) = self.asm51.segments.location() else {
            return false;
        };
        match word {
            "org" => self.asm51_origin(space, &mut cur, stmt.span),
            "ds" | "defs" | "dsb" | "blk" | "space" | "res" | "dbit" => {
                if space == AddressSpace::Bit && word != "dbit" {
                    self.diags
                        .error(stmt.span, "use DBIT to reserve bits in BSEG");
                    return true;
                }
                let Some(e) = self.parse_expr(&mut cur) else {
                    return true;
                };
                self.expect_end(&mut cur);
                let Some(count) = self.eval_absolute(e, "a reservation count") else {
                    return true;
                };
                if count < 0 {
                    self.diags
                        .error(self.exprs.span(e), "a reservation count cannot be negative");
                } else if count > space.limit() + 1 - i64::from(pc) {
                    self.diags.error(
                        self.exprs.span(e),
                        format!("reservation exceeds the {} address range", space.name()),
                    );
                } else {
                    self.asm51
                        .segments
                        .counters
                        .insert(space, pc + count as u32);
                }
            }
            "using" | "include" | "end" | "arch" | "set" | "equ" | "extern" | "extrn"
            | "public" | "global" | "globl" | "xdef" | "xref" | "error" | "warning" => {
                return false;
            }
            _ if dialect::is_conditional(Dialect::EightBit, word) => return false,
            _ => self.diags.error(
                stmt.span,
                "switch to CSEG before emitting instructions or initialized data",
            ),
        }
        true
    }

    fn asm51_origin(&mut self, space: AddressSpace, cur: &mut Cursor<'_>, span: Span) {
        if cur.is_empty() {
            self.diags
                .error(span, "expected an absolute segment address");
            return;
        }
        let mark = self.exprs.len();
        let Some(e) = self.parse_expr(cur) else {
            return;
        };
        self.expect_end(cur);
        match self.asm51_space(e, 0) {
            Err(msg) => self.diags.error(self.exprs.span(e), msg),
            Ok(Some(found)) if found != space => self.diags.error(
                self.exprs.span(e),
                format!(
                    "expected a {} address, found {}",
                    space.name(),
                    found.name()
                ),
            ),
            // ORG $+n moves relative to a code position that can change
            // as the assembler shortens jumps. Keep the expression live.
            _ if space == AddressSpace::Code
                && self.exprs.nodes[mark..]
                    .iter()
                    .any(|node| matches!(node.kind, ExprKind::Here)) =>
            {
                self.asm51_select(space, None, span);
                self.emit_org(e, 0, span);
            }
            _ => {
                let Some(addr) = self.eval_absolute(e, "a segment origin") else {
                    return;
                };
                if !(0..=space.limit()).contains(&addr) {
                    self.diags.error(
                        self.exprs.span(e),
                        format!("{} origin is out of range", space.name()),
                    );
                } else {
                    self.asm51_select(space, Some(addr as u32), span);
                }
            }
        }
    }

    fn asm51_select(&mut self, space: AddressSpace, addr: Option<u32>, span: Span) {
        if space == AddressSpace::Code {
            self.asm51.segments.active = None;
            let section = self.standard_section(".text");
            if self.cur != section {
                self.set_section(section);
            }
            self.asm51.segments.code = Some((section, span));
            if let Some(addr) = addr {
                let e = self.exprs.int(u64::from(addr), span);
                self.origin(e, span);
            }
        } else {
            self.asm51.segments.active = Some(space);
            if let Some(addr) = addr {
                self.asm51.segments.counters.insert(space, addr);
            }
        }
    }

    pub(super) fn asm51_check_code(&mut self) {
        if let Some((section, span)) = self.asm51.segments.code {
            let text = self.section(section);
            if text.addr.saturating_add(text.size) > 0x10000 {
                let limit = 0x10000_u64.saturating_sub(text.addr);
                let span = text
                    .frags
                    .iter()
                    .find(|f| f.offset.saturating_add(f.size()) > limit)
                    .map_or(span, |f| f.span);
                self.diags
                    .error(span, "CSEG extends beyond the 64 KiB code space");
            }
        }
    }
}
