//! Intel ASM51 controls, register banks and typed addresses.

use std::collections::HashMap;

mod segments;
pub(super) use segments::keyword;

use super::{Arg, Operand, bit_branch_op, branch_op};
use crate::arch::{AsmCtx, Request};
use crate::assembler::Assembler;
use crate::expr::{BinOp, ExprKind, ExprRef, UnOp, eval_bit_address};
use crate::intern::Name;
use crate::lexer::{Dialect, Punct};
use crate::parser::{Body, Statement};
use crate::source::Span;
use crate::symbol::{SymbolId, SymbolValue};

/// With no device definitions, CY is an ordinary user symbol. The
/// register C remains available for instructions that take the carry.
pub(crate) const NOMOD51: u64 = 1;

/// ASM51 distinguishes addresses that have the same numerical value but
/// require different instructions. SFR and SFRB both name DATA bytes.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum AddressSpace {
    Data,
    Idata,
    Xdata,
    Code,
    Bit,
    Sfr,
    Sfrb,
}

impl AddressSpace {
    fn from_word(word: &str) -> Option<Self> {
        Some(match word.to_ascii_lowercase().as_str() {
            "data" => Self::Data,
            "idata" => Self::Idata,
            "xdata" => Self::Xdata,
            "code" => Self::Code,
            "bit" => Self::Bit,
            "sfr" => Self::Sfr,
            "sfrb" => Self::Sfrb,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Data => "DATA",
            Self::Idata => "IDATA",
            Self::Xdata => "XDATA",
            Self::Code => "CODE",
            Self::Bit => "BIT",
            Self::Sfr => "SFR",
            Self::Sfrb => "SFRB",
        }
    }

    fn space(self) -> Self {
        match self {
            Self::Sfr | Self::Sfrb => Self::Data,
            other => other,
        }
    }

    fn limit(self) -> i64 {
        match self {
            Self::Code | Self::Xdata => 0xffff,
            _ => 0xff,
        }
    }
}

#[derive(Clone, Copy)]
struct Check {
    expr: ExprRef,
    space: AddressSpace,
    declaration: bool,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) prelude: Span,
    module: Option<bool>,
    started: bool,
    // Associate a type with a definition, so replacing one of the
    // predefined symbols also replaces its type.
    types: HashMap<ExprRef, AddressSpace>,
    // The value captured at a reference to a redefinable EQU alias can
    // have a different type from the declaration that uses it.
    bound: HashMap<ExprRef, Result<AddressSpace, &'static str>>,
    checks: Vec<Check>,
    selectors: Vec<(ExprRef, ExprRef)>,
    scanned: usize,
    segments: segments::Segments,
}

impl State {
    pub(crate) fn no_module(&self) -> bool {
        self.module == Some(false)
    }

    fn predefined(&self, span: Span) -> bool {
        (self.prelude.lo..self.prelude.hi).contains(&span.lo)
    }

    pub(crate) fn operand(&mut self, expr: ExprRef, space: AddressSpace) {
        self.checks.push(Check {
            expr,
            space,
            declaration: false,
        });
    }
}

/// Only addresses require a particular space. An immediate can load the
/// address of any object, e.g. MOV DPTR,#buffer for an XDATA buffer.
pub(super) fn check_operands(cx: &mut AsmCtx<'_>, m: &str, args: &[Operand]) {
    use AddressSpace::*;
    for (i, arg) in args.iter().enumerate() {
        let (Arg::Value(e) | Arg::NotBit(e) | Arg::Cy(e)) = arg.arg else {
            continue;
        };
        if matches!(cx.exprs.get(e).kind, ExprKind::Int(_)) {
            continue;
        }
        let space = match m {
            "ljmp" | "ajmp" | "jmp" | "lcall" | "acall" | "call" => Code,
            "djnz" | "cjne" if i + 1 == args.len() => Code,
            _ if branch_op(m).is_some() => Code,
            _ if bit_branch_op(m).is_some() => {
                if i == 0 {
                    Bit
                } else {
                    Code
                }
            }
            "clr" | "cpl" | "setb" => Bit,
            "mov" if args.iter().any(Operand::is_c) => Bit,
            "anl" | "orl" if args[0].is_c() => Bit,
            _ => Data,
        };
        cx.requests.push(Request::CheckMcs51Address(e, space));
    }
}

impl Assembler {
    pub(crate) fn asm51_active(&self) -> bool {
        self.options.dialect == Dialect::EightBit && matches!(self.arch.name(), "8051" | "8052")
    }

    /// MOD51 and NOMOD51 are primary controls. Only the backend's own
    /// predefined names can disappear, before the program has used them.
    pub(crate) fn asm51_control(&mut self, stmt: &Statement) -> bool {
        if self.asm51.predefined(stmt.span) {
            // Switching from the 8051 to the 8052 may introduce a Timer 2
            // name that the program's own device header already supplied.
            return matches!(stmt.body, Some(Body::Assign { name, .. })
                if self.symbols.lookup(name).is_some_and(|id| self.symbols.get(id).is_defined()));
        }
        let [dollar, word, tail @ ..] = stmt.toks.as_slice() else {
            self.asm51.started |= !stmt.toks.is_empty();
            return false;
        };
        if !dollar.is_punct(Punct::Dollar) {
            self.asm51.started = true;
            return false;
        }
        let module = match word
            .ident()
            .map(|n| self.interner.get(n).to_ascii_lowercase())
            .as_deref()
        {
            Some("mod51") => true,
            Some("nomod51") => false,
            _ => return false,
        };
        if !tail.is_empty() {
            self.diags.error(
                tail[0].span,
                "unexpected operand after ASM51 module control",
            );
        } else if self.asm51.started {
            self.diags
                .error(stmt.span, "ASM51 module control must precede the program");
        } else if self.asm51.module.is_some() {
            self.diags
                .error(stmt.span, "duplicate ASM51 module control");
        } else {
            self.asm51.module = Some(module);
            if !module {
                self.arch_state.private |= NOMOD51;
                for i in 0..self.symbols.len() {
                    let sym = self.symbols.get_mut(SymbolId(i as u32));
                    if self.asm51.predefined(sym.def_span) {
                        sym.value = SymbolValue::Undefined;
                    }
                }
            }
        }
        true
    }

    /// AS's stddef51.inc selects one of the CPU's four register banks.
    /// A bank switch affects subsequent ARn operands and emits no bytes.
    pub(crate) fn asm51_using(&mut self, stmt: &Statement) {
        let mut cur = stmt.arg_cursor();
        let Some(e) = self.parse_expr(&mut cur) else {
            return;
        };
        self.expect_end(&mut cur);
        let Some(bank) = self.eval_absolute(e, "a USING register bank") else {
            return;
        };
        if !(0..=3).contains(&bank) {
            self.diags.error(
                self.exprs.span(e),
                "USING requires a register bank from 0 to 3",
            );
            return;
        }
        for n in 0..8 {
            let value = self.exprs.int((bank * 8 + n) as u64, stmt.span);
            for prefix in ["AR", "ar"] {
                let name = self.interner.intern(&format!("{prefix}{n}"));
                self.set_symbol(name, value, stmt.span);
            }
        }
    }

    pub(crate) fn asm51_declaration(&mut self, stmt: &Statement, name: Name, expr: ExprRef) {
        let Some(space) = stmt
            .toks
            .get(..stmt.args)
            .and_then(|args| args.last())
            .and_then(|t| t.ident())
            .and_then(|n| AddressSpace::from_word(self.interner.get(n)))
        else {
            return;
        };
        self.asm51.types.insert(expr, space.space());
        if self.asm51.predefined(stmt.span) {
            return;
        }
        if let Some(id) = self.symbols.lookup(name) {
            self.symbols.get_mut(id).redefinable = false;
        }
        self.asm51.checks.push(Check {
            expr,
            space,
            declaration: true,
        });
    }

    pub(crate) fn asm51_bind_type(&mut self, bound: ExprRef, value: ExprRef) {
        let space = match self.asm51.types.get(&value) {
            Some(&space) => Ok(space),
            None => match self.asm51_space(value, 0).transpose() {
                Some(space) => space,
                None => return,
            },
        };
        self.asm51.bound.insert(bound, space);
    }

    /// An address plus a constant stays in its address space. A difference
    /// within one space, or an extracted byte, is an ordinary number.
    fn asm51_space(&self, e: ExprRef, depth: usize) -> Result<Option<AddressSpace>, &'static str> {
        if depth > 64 {
            return Err("circular MCS-51 address expression");
        }
        let symbol = |id| match self.symbols.get(id).value {
            SymbolValue::Expr(value) => match self.asm51.types.get(&value) {
                Some(&space) => Ok(Some(space)),
                None => self.asm51_space(value, depth + 1),
            },
            SymbolValue::Label { section, .. } if self.section(section).flags.exec => {
                Ok(Some(AddressSpace::Code))
            }
            _ => Ok(None),
        };
        let space = |expr| self.asm51_space(expr, depth + 1);
        match self.exprs.get(e).kind {
            ExprKind::Int(_) => self.asm51.bound.get(&e).copied().transpose(),
            ExprKind::Sym(n) => self.symbols.lookup(n).map_or(Ok(None), symbol),
            ExprKind::SymId(id) => symbol(id),
            ExprKind::Unary(UnOp::Plus, a) => space(a),
            ExprKind::Binary(BinOp::BitAddr, _, _) => Ok(Some(AddressSpace::Bit)),
            ExprKind::Binary(BinOp::Add, a, b) => match (space(a)?, space(b)?) {
                (Some(_), Some(_)) => Err("cannot add two MCS-51 addresses"),
                (left, right) => Ok(left.or(right)),
            },
            ExprKind::Binary(BinOp::Sub, a, b) => match (space(a)?, space(b)?) {
                (left, None) => Ok(left),
                (left, right) if left == right => Ok(None),
                _ => Err("cannot subtract addresses in different MCS-51 spaces"),
            },
            _ => Ok(None),
        }
    }

    /// A byte.bit selector needs a DATA byte even in an immediate, a
    /// data list, or an EQU. Scan each expression once across includes.
    pub(crate) fn asm51_selectors(&mut self, mark: usize) {
        let start = self.asm51.scanned.max(mark);
        self.asm51.scanned = self.exprs.len();
        for node in &self.exprs.nodes[start..] {
            if let ExprKind::Binary(BinOp::BitAddr, byte, bit) = node.kind {
                self.asm51.selectors.push((byte, bit));
            }
        }
    }

    pub(crate) fn check_asm51_addresses(&mut self) {
        self.asm51_check_code();
        for (byte, bit) in std::mem::take(&mut self.asm51.selectors) {
            match self.asm51_space(byte, 0) {
                Err(msg) => self.diags.error(self.exprs.span(byte), msg),
                Ok(Some(space)) if space != AddressSpace::Data => self
                    .diags
                    .error(self.exprs.span(byte), "a bit selector requires a DATA byte"),
                _ => {}
            }
            if !matches!(self.asm51_space(bit, 0), Ok(None)) {
                self.diags.error(
                    self.exprs.span(bit),
                    "a bit number must be an absolute number",
                );
            }
        }
        for Check {
            expr,
            space,
            declaration,
        } in std::mem::take(&mut self.asm51.checks)
        {
            let span = self.exprs.span(expr);
            match self.asm51_space(expr, 0) {
                Err(message) => self.diags.error(span, message),
                Ok(Some(found)) if found != space.space() => self.diags.error(
                    span,
                    format!(
                        "expected a {} address, found {}",
                        space.space().name(),
                        found.name()
                    ),
                ),
                _ if declaration => {
                    let value = match self.eval_ref(expr) {
                        Ok(v) => self.resolve_value(v),
                        Err(err) => {
                            self.diags.emit(err.into_diagnostic());
                            continue;
                        }
                    };
                    let Some(value) = value else {
                        self.diags
                            .error(span, "unresolved MCS-51 address declaration");
                        continue;
                    };
                    if !(0..=space.limit()).contains(&value) {
                        self.diags.error(
                            span,
                            format!(
                                "{} address {value} is out of range (0 to {})",
                                space.name(),
                                space.limit()
                            ),
                        );
                    } else if space == AddressSpace::Sfrb
                        && let Err(err) = eval_bit_address(value, 0, span)
                    {
                        self.diags.emit(err.into_diagnostic());
                    }
                }
                _ => {}
            }
        }
    }
}
