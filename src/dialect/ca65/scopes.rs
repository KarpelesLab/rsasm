//! ca65 lexical scopes, including forward references to names which
//! shadow a symbol in an enclosing scope.

mod records;

use std::collections::{HashMap, HashSet};

use crate::assembler::Assembler;
use crate::dialect::{Alias, lookup_dotted};
use crate::expr::ExprKind;
use crate::intern::{Interner, Name};
use crate::lexer::{Dialect, Punct, TokKind, Token};
use crate::parser::{Body, LabelDef, Statement};
use crate::section::SectionId;
use crate::source::Span;
use crate::symbol::SymbolValue;

/// Turn a namespace path into one identifier before the statement parser
/// consumes the colons. Both `foo :: bar` and `::foo::bar` are legal.
pub(crate) fn join_names(
    toks: &mut Vec<Token>,
    names: &mut Interner,
    keyword: impl Fn(&str) -> bool,
) {
    let mut i = 0;
    let mut end = 0;
    while i < toks.len() {
        if let [a, b, tok, ..] = &toks[i..]
            && a.is_punct(Punct::Colon)
            && b.is_punct(Punct::Colon)
            && let Some(next) = tok.ident()
        {
            let mut start = a.span;
            let mut spaced = a.preceded_by_space;
            let mut name = String::new();
            if end != 0
                && let Some(prev) = toks[end - 1].ident()
                && !(a.preceded_by_space && keyword(names.get(prev)))
            {
                end -= 1;
                name.push_str(names.get(prev));
                start = toks[end].span;
                spaced = toks[end].preceded_by_space;
            }
            name.push_str("::");
            name.push_str(names.get(next));
            toks[end] = Token {
                kind: TokKind::Ident(names.intern(&name)),
                span: start.to(tok.span),
                preceded_by_space: spaced,
            };
            i += 3;
        } else {
            toks[end] = toks[i];
            i += 1;
        }
        end += 1;
    }
    toks.truncate(end);
}

pub(super) fn directive(name: &str) -> bool {
    matches!(
        name,
        ".scope"
            | ".proc"
            | ".endscope"
            | ".endproc"
            | ".struct"
            | ".union"
            | ".endstruct"
            | ".endunion"
            | ".tag"
    )
}

#[derive(Default)]
pub(crate) struct Scopes {
    stack: Vec<Frame>,
    known: HashSet<String>,
    sizes: HashMap<String, TokKind>,
    records: Vec<records::Record>,
    types: HashMap<String, i64>,
    // Search paths for unqualified forward references. An explicit
    // definition of foo::bar may appear even after foo has closed.
    fallbacks: HashMap<Name, (Name, Name)>,
    pending_sizes: Vec<PendingSize>,
    next: u32,
}

struct PendingSize {
    key: Name,
    name: Name,
    span: Span,
    prefixes: Vec<String>,
}

struct Frame {
    prefix: String,
    directive: &'static str,
    span: Span,
    start: Option<SegmentStarts>,
    // A plain reference can bind to an enclosing scope if no local
    // definition appears. Explicitly qualified names never fall back.
    pending: HashMap<Name, (Name, Name)>,
}

/// ca65 opens a span in each segment and keeps the first nonempty
/// one. The active segment comes first, followed by the predefined
/// segments in ca65 order and then custom segments in creation order.
struct SegmentStarts {
    active: SectionId,
    first: Vec<u32>,
}

impl SegmentStarts {
    fn capture(asm: &mut Assembler) -> Self {
        let first = asm
            .sections
            .iter_mut()
            .map(|s| {
                s.seal();
                s.next_frag_index()
            })
            .collect();
        Self {
            active: asm.cur,
            first,
        }
    }

    fn size(&self, asm: &mut Assembler, span: Span) -> Option<TokKind> {
        let (_, section, frag, size) = asm
            .sections
            .iter()
            .filter_map(|s| {
                // Sections created after entry start at the beginning.
                let frag = self.first.get(s.id.0 as usize).copied().unwrap_or(0);
                if frag == s.next_frag_index() {
                    return None;
                }
                let size = super::fixed_size(asm, s.id, frag);
                if size == Some(0) {
                    return None;
                }
                let priority = match asm.interner.get(s.name) {
                    _ if s.id == self.active => 0,
                    ".text" => 1,
                    ".rodata" => 2,
                    ".bss" => 3,
                    ".data" => 4,
                    "ZEROPAGE" => 5,
                    "NULL" => 6,
                    _ => 7,
                };
                Some((priority, s.id, frag, size))
            })
            .min_by_key(|entry| entry.0)?;
        Some(match size {
            Some(n) => TokKind::Int(n),
            None => {
                let start = asm.anon_label_at(section, frag, span);
                super::size_expression(asm, section, start, span)
            }
        })
    }
}

impl Scopes {
    pub(crate) fn finish(&self, asm: &mut Assembler) {
        for frame in &self.stack {
            asm.diags
                .error(frame.span, format!("unclosed `{}`", frame.directive));
        }
        for record in &self.records {
            asm.diags
                .error(record.span, format!("unclosed `{}`", record.directive));
        }
        let mut sizes = HashMap::new();
        for pending in &self.pending_sizes {
            let prefixes = pending.prefixes.iter().map(String::as_str);
            let kind = match self.lookup_size(asm, pending.name, prefixes) {
                Some(TokKind::Int(n)) => ExprKind::Int(n),
                Some(TokKind::Ident(n)) => ExprKind::Sym(n),
                _ => {
                    Self::unknown_size(asm, pending.name, pending.span);
                    ExprKind::Int(0)
                }
            };
            sizes.insert(pending.key, kind);
        }
        if !self.fallbacks.is_empty() || !sizes.is_empty() {
            for node in &mut asm.exprs.nodes {
                if let ExprKind::Sym(name) = &mut node.kind {
                    if let Some(size) = sizes.get(name) {
                        node.kind = size.clone();
                        continue;
                    }
                    // Each step goes strictly outwards by one lexical level.
                    while let Some(&(local, parent)) = self.fallbacks.get(name) {
                        if asm.symbols.lookup(local).is_some() {
                            *name = local;
                            break;
                        }
                        *name = parent;
                    }
                }
            }
        }
    }

    fn prefix(&self) -> &str {
        self.prefixes().next().unwrap()
    }

    fn prefixes(&self) -> impl Iterator<Item = &str> {
        self.records
            .iter()
            .rev()
            .filter_map(|record| record.prefix.as_deref())
            .chain(self.stack.iter().rev().map(|frame| frame.prefix.as_str()))
            .chain(std::iter::once(""))
    }

    fn explicit(&self, asm: &mut Assembler, name: Name, span: Span) -> Name {
        let raw = asm.interner.get(name);
        let path = raw.strip_prefix("::").unwrap_or(raw);
        let Some((scope, leaf)) = path.rsplit_once("::") else {
            let global = path.to_owned();
            return asm.interner.intern(&global);
        };
        let first = scope.split("::").next().unwrap();
        for prefix in self.prefixes().filter(|p| p.is_empty() || raw == path) {
            // Once the first component matches, all later components
            // must exist beneath it in that same namespace.
            if self.known.contains(&format!("{prefix}{first}")) {
                let full = format!("{prefix}{scope}");
                if self.known.contains(&full) {
                    return asm.interner.intern(&format!("{full}::{leaf}"));
                }
                break;
            }
        }
        asm.diags.error(span, format!("no such scope `{scope}`"));
        name
    }

    fn definition(&self, asm: &mut Assembler, name: Name, span: Span) -> Name {
        let text = asm.interner.get(name);
        if text.contains("::") {
            self.explicit(asm, name, span)
        } else if self.prefix().is_empty() || text.contains('\0') {
            name
        } else {
            asm.interner.intern(&format!("{}{text}", self.prefix()))
        }
    }

    fn reference(
        &mut self,
        asm: &mut Assembler,
        name: Name,
        span: Span,
        defined_test: bool,
    ) -> Name {
        let text = asm.interner.get(name);
        if text.contains('\0') {
            return name;
        }
        if text.contains("::") {
            return self.explicit(asm, name, span);
        }
        if !self.records.is_empty() {
            return self.definition(asm, name, span);
        }
        if self.stack.is_empty() || text.starts_with('.') {
            return name;
        }
        let full = format!("{}{text}", self.prefix());
        let local = asm.interner.intern(&full);
        if asm.symbols.lookup(local).is_some() {
            return local;
        }
        let parent = self.prefixes().skip(1).find_map(|prefix| {
            let key = asm
                .interner
                .lookup(&format!("{prefix}{}", asm.interner.get(name)))?;
            asm.symbols.lookup(key).map(|id| (key, id))
        });
        let pending = asm.interner.intern(&format!(".L\0search.{full}"));
        if defined_test {
            if self.stack.last().unwrap().pending.contains_key(&pending) {
                return local;
            }
            return parent.map_or(local, |(p, _)| p);
        }
        self.stack
            .last_mut()
            .unwrap()
            .pending
            .insert(pending, (local, name));
        // ca65 uses an already visible definition to choose the address
        // width, even though a later local definition can change the value.
        if let Some((_, id)) = parent {
            let sym = asm.symbols.get(id);
            if sym.zero_page
                || match sym.value {
                    SymbolValue::Expr(_) => asm
                        .symbol_number(id)
                        .is_some_and(|v| (0..=255).contains(&v)),
                    SymbolValue::Label { section, .. } => asm.section(section).zero_page,
                    _ => false,
                }
            {
                let id = asm.symbols.intern(pending, span);
                asm.symbols.get_mut(id).zero_page = true;
            }
        }
        pending
    }

    fn open(&mut self, asm: &mut Assembler, stmt: &mut Statement, procedure: bool) {
        let kind = if procedure { ".proc" } else { ".scope" };
        let args = stmt.arg_cursor();
        let named = !args.rest().is_empty();
        let path = match args.rest() {
            [] if !procedure => {
                self.next += 1;
                format!("{}.L\0scope.{}", self.prefix(), self.next)
            }
            [token, tail @ ..] if token.ident().is_some() => {
                let name = token.ident().unwrap();
                let text = asm.interner.get(name);
                if text.contains("::") || text.starts_with('@') {
                    asm.diags
                        .error(token.span, "expected an unqualified scope name");
                    return;
                }
                let valid_size = match tail {
                    [] => true,
                    [colon, size] if colon.is_punct(Punct::Colon) => {
                        size.ident().is_some_and(|n| {
                            match asm.interner.get(n).to_ascii_lowercase().as_str() {
                                "zeropage" | "zp" | "direct" | "absolute" | "abs" | "near" => true,
                                "far" => matches!(asm.arch.name(), "65802" | "65816"),
                                _ => false,
                            }
                        })
                    }
                    _ => false,
                };
                if !valid_size {
                    asm.diags.error(stmt.span, "invalid scope address size");
                    return;
                }
                let path = format!("{}{text}", self.prefix());
                if !self.known.insert(path.clone()) {
                    asm.diags
                        .error(token.span, format!("duplicate scope `{text}`"));
                }
                if procedure {
                    asm.ca65_labels.scope += 1;
                    stmt.labels
                        .push(LabelDef::Named(asm.interner.intern(&path), token.span));
                }
                path
            }
            _ => {
                asm.diags
                    .error(stmt.span, format!("expected a name after `{kind}`"));
                return;
            }
        };
        self.stack.push(Frame {
            start: named.then(|| SegmentStarts::capture(asm)),
            prefix: format!("{path}::"),
            directive: kind,
            span: stmt.span,
            pending: HashMap::new(),
        });
    }

    fn close(&mut self, asm: &mut Assembler, span: Span, procedure: bool) {
        let kind = if procedure { ".proc" } else { ".scope" };
        if self.stack.last().is_none_or(|f| f.directive != kind) {
            asm.diags.error(span, format!("no open `{kind}`"));
            return;
        }
        let frame = self.stack.pop().unwrap();
        if let Some(start) = frame.start
            && let Some(size) = start.size(asm, span)
        {
            let path = frame.prefix.trim_end_matches("::");
            self.sizes.insert(path.to_owned(), size);
        }
        for (key, (local, name)) in frame.pending {
            let parent = if asm.symbols.lookup(local).is_some() {
                local
            } else {
                self.reference(asm, name, frame.span, false)
            };
            self.fallbacks.insert(key, (local, parent));
        }
    }

    fn lookup_size<'a>(
        &self,
        asm: &Assembler,
        name: Name,
        prefixes: impl Iterator<Item = &'a str>,
    ) -> Option<TokKind> {
        let lookup = |path: &str| {
            self.sizes.get(path).copied().or_else(|| {
                // An empty procedure has no size, despite its entry label.
                if self.known.contains(path) {
                    return None;
                }
                let name = asm.interner.lookup(path)?;
                asm.ca65_labels.sizes.get(&name).copied()
            })
        };
        let raw = asm.interner.get(name);
        if let Some(global) = raw.strip_prefix("::") {
            return lookup(global);
        }
        if raw.contains('\0') {
            return lookup(raw);
        }
        // ca65 searches for a scope before consulting the closest symbol.
        // For an explicit path, only the first component may search upwards.
        let mut symbol = None;
        for prefix in prefixes {
            if let Some((first, _)) = raw.split_once("::") {
                if self.known.contains(&format!("{prefix}{first}")) {
                    return lookup(&format!("{prefix}{raw}"));
                }
                continue;
            }
            let path = format!("{prefix}{raw}");
            if self.known.contains(&path) {
                return lookup(&path);
            }
            if symbol.is_none()
                && let Some(n) = asm.interner.lookup(&path)
                && asm
                    .symbols
                    .lookup(n)
                    .is_some_and(|id| asm.symbols.get(id).is_defined())
            {
                symbol = Some(n);
            }
        }
        symbol.and_then(|n| lookup(asm.interner.get(n)))
    }

    fn unknown_size(asm: &mut Assembler, name: Name, span: Span) {
        let raw = asm.interner.get(name);
        let text = super::local_name(raw).unwrap_or(raw);
        asm.diags
            .error(span, format!("size of `{text}` is unknown"));
    }

    fn can_defer_size(&self, asm: &Assembler, stmt: &Statement) -> bool {
        if !self.records.is_empty() {
            return false;
        }
        match stmt.body {
            Some(Body::Insn { .. } | Body::Assign { .. }) => true,
            Some(Body::Directive { name, .. }) => matches!(
                lookup_dotted(
                    Dialect::EightBit,
                    asm.interner.get(name).trim_start_matches('.')
                ),
                Some(Alias::Data(_) | Alias::ByteOf(_) | Alias::BigWord | Alias::Gas(".space"))
            ),
            _ => false,
        }
    }

    fn sizes(&mut self, asm: &mut Assembler, stmt: &mut Statement) {
        let mut i = stmt.args;
        while i < stmt.toks.len() {
            if stmt.toks[i]
                .ident()
                .is_some_and(|n| asm.interner.get(n).eq_ignore_ascii_case(".sizeof"))
            {
                let span = stmt.toks[i].span;
                let [_, left, name, right, ..] = &stmt.toks[i..] else {
                    asm.diags.error(span, "expected `.sizeof(name)`");
                    return;
                };
                let Some(name) = name
                    .ident()
                    .filter(|_| left.is_punct(Punct::LParen) && right.is_punct(Punct::RParen))
                else {
                    asm.diags.error(span, "expected `.sizeof(name)`");
                    return;
                };
                let span = span.to(right.span);
                let kind = if let Some(size) = self.lookup_size(asm, name, self.prefixes()) {
                    size
                } else if self.can_defer_size(asm, stmt) {
                    // An rsasm extension. Save the search path at the use,
                    // before the surrounding scopes close or change.
                    let key = asm
                        .interner
                        .intern(&format!(".L\0sizeof.{}", self.pending_sizes.len()));
                    self.pending_sizes.push(PendingSize {
                        key,
                        name,
                        span,
                        prefixes: self.prefixes().map(str::to_owned).collect(),
                    });
                    TokKind::Ident(key)
                } else {
                    Self::unknown_size(asm, name, span);
                    TokKind::Int(0)
                };
                stmt.toks[i].kind = kind;
                stmt.toks[i].span = span;
                stmt.toks.drain(i + 1..i + 4);
            }
            i += 1;
        }
    }

    pub(crate) fn process(&mut self, asm: &mut Assembler, stmt: &mut Statement) {
        if self.record_statement(asm, stmt) {
            return;
        }
        for label in &mut stmt.labels {
            if let LabelDef::Named(name, span) = label {
                *name = self.definition(asm, *name, *span);
            }
        }
        let mut defined_test = false;
        let mut instruction = false;
        let mut declaration = false;
        match stmt.body {
            Some(Body::Directive { name, .. }) => {
                let word = asm.interner.get(name);
                match word {
                    ".tag" => {
                        self.sizes(asm, stmt);
                        self.allocate_tag(asm, stmt);
                        return;
                    }
                    ".proc" | ".scope" => {
                        self.open(asm, stmt, word == ".proc");
                        stmt.body = None;
                        return;
                    }
                    ".endproc" | ".endscope" => {
                        if stmt.args < stmt.toks.len() {
                            asm.diags
                                .error(stmt.span, "unexpected tokens after end of scope");
                        }
                        self.close(asm, stmt.span, word == ".endproc");
                        stmt.body = None;
                        return;
                    }
                    ".ifdef" | ".ifndef" => defined_test = true,
                    ".export" | ".import" | ".global" | ".globl" | ".exportzp" | ".importzp"
                    | ".globalzp" => declaration = true,
                    ".macro" | ".endmacro" | ".segment" | ".setcpu" | ".smart" | ".arch"
                    | ".include" => return,
                    _ => {}
                }
            }
            Some(Body::Assign { ref mut name, span }) => {
                *name = self.definition(asm, *name, span);
                if asm.interner.get(*name).contains("::")
                    && stmt.args > 0
                    && stmt.toks[stmt.args - 1].is_punct(Punct::Eq)
                    && asm
                        .symbols
                        .lookup(*name)
                        .is_some_and(|id| asm.symbols.get(id).is_defined())
                {
                    asm.diags.error(
                        span,
                        format!("symbol `{}` is already defined", asm.interner.get(*name)),
                    );
                }
            }
            Some(Body::Insn { .. }) => instruction = true,
            _ => {}
        }
        self.sizes(asm, stmt);
        for i in stmt.args..stmt.toks.len() {
            let tok = stmt.toks[i];
            let Some(name) = tok.ident() else {
                continue;
            };
            let text = asm.interner.get(name);
            if instruction
                && (stmt
                    .toks
                    .get(i + 1)
                    .is_some_and(|t| t.is_punct(Punct::Colon))
                    || matches!(text, "a" | "A" | "x" | "X" | "y" | "Y")
                    || (i > stmt.args
                        && stmt.toks[i - 1].is_punct(Punct::Comma)
                        && matches!(text, "s" | "S" | "sp" | "SP" | "Sp" | "sP" | "z" | "Z"))
                    || (matches!(text, "q" | "Q") && asm.arch.name() == "45gs02"))
            {
                continue;
            }
            let value = if declaration {
                self.definition(asm, name, tok.span)
            } else {
                self.reference(asm, name, tok.span, defined_test)
            };
            stmt.toks[i].kind = TokKind::Ident(value);
        }
    }
}
