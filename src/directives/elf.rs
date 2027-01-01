//! GNU ELF section declarations. The section name alone does not identify
//! an input section. In particular a retained copy, a COMDAT member and
//! a link-order section may each need a separate header of the same name.

use super::{builtin_section, builtin_section_flags, builtin_section_kind};
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::intern::Name;
use crate::lexer::{Punct, TokKind};
use crate::output::Format;
use crate::output::elf::{
    SHF_ALLOC, SHF_EXCLUDE, SHF_EXECINSTR, SHF_GNU_MBIND, SHF_GNU_RETAIN, SHF_GROUP,
    SHF_LINK_ORDER, SHF_MERGE, SHF_STRINGS, SHF_TLS, SHF_WRITE, SHF_X86_64_LARGE, elf_flags,
};
use crate::section::{SectionFlags, SectionId, SectionKind};
use crate::source::Span;

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub(crate) struct SectionKey {
    pub(crate) group: Option<Name>,
    pub(crate) unique: Option<u32>,
    pub(crate) retain: bool,
    pub(crate) order: Option<Order>,
    pub(crate) mbind: u32,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Order {
    Index(u32),
    Symbol(Name),
    Section(SectionId),
}

/// AMD64 psABI table 4.4. GCC names these sections without an explicit
/// type or the processor-specific 'l' flag.
fn large_section(text: &str) -> Option<(SectionKind, SectionFlags)> {
    use SectionKind::{Nobits, Progbits};
    if builtin_section(text, ".lbss") {
        Some((Nobits, SectionFlags::bss()))
    } else if builtin_section(text, ".lrodata") || text == ".lrodata1" {
        Some((Progbits, SectionFlags::rodata()))
    } else if builtin_section(text, ".ldata") || matches!(text, ".ldata1" | ".lgot") {
        Some((Progbits, SectionFlags::data()))
    } else if builtin_section(text, ".ltext") || text == ".lplt" {
        Some((Progbits, SectionFlags::text()))
    } else {
        None
    }
}

fn generic_flags(bits: u64) -> SectionFlags {
    SectionFlags {
        write: bits & SHF_WRITE != 0,
        alloc: bits & SHF_ALLOC != 0,
        exec: bits & SHF_EXECINSTR != 0,
        merge: bits & SHF_MERGE != 0,
        strings: bits & SHF_STRINGS != 0,
        group: bits & SHF_GROUP != 0,
        tls: bits & SHF_TLS != 0,
    }
}

impl Assembler {
    fn section_bits(&mut self, mut letters: &str, span: Span) -> Option<(u64, bool)> {
        let mut bits = 0;
        let mut entry_size = false;
        while let Some(c) = letters.chars().next() {
            // Consume a complete number before interpreting more letters.
            // In particular the x in 0x2 does not request executable code.
            if c.is_ascii_digit() {
                let radix = if letters.starts_with("0x") || letters.starts_with("0X") {
                    letters = &letters[2..];
                    16
                } else if c == '0' {
                    8
                } else {
                    10
                };
                let end = letters
                    .find(|ch: char| !ch.is_digit(radix))
                    .unwrap_or(letters.len());
                let Ok(n) = u64::from_str_radix(&letters[..end], radix) else {
                    self.diags.error(span, "invalid numeric ELF section flags");
                    return None;
                };
                bits |= n;
                letters = &letters[end..];
                continue;
            }
            let (letter, rest) = letters.split_at(c.len_utf8());
            letters = rest;
            bits |= match c {
                'a' => SHF_ALLOC,
                'w' => SHF_WRITE,
                'x' => SHF_EXECINSTR,
                'M' => SHF_MERGE,
                'S' => SHF_STRINGS,
                'T' => SHF_TLS,
                'G' => SHF_GROUP,
                'R' => SHF_GNU_RETAIN,
                'e' => SHF_EXCLUDE,
                'o' => SHF_LINK_ORDER,
                'd' => SHF_GNU_MBIND,
                'l' if self.target().elf_machine() == 62 => SHF_X86_64_LARGE,
                '?' => 0,
                'E' => {
                    entry_size = true;
                    0
                }
                _ => {
                    let processor = self.arch.elf_section_flags(letter);
                    if processor == 0 && self.options.format == Format::Elf {
                        self.diags
                            .error(span, format!("unknown ELF section flag `{c}`"));
                        return None;
                    }
                    processor
                }
            };
        }
        if bits > u64::from(u32::MAX) && crate::output::elf::class_bytes(self.target()) == 4 {
            self.diags.error(span, "section flags do not fit in ELF32");
            return None;
        }
        Some((bits, entry_size))
    }

    fn section_number(&mut self, cur: &mut Cursor<'_>, what: &str) -> Option<u32> {
        let at = cur.peek().span;
        let expr = self.parse_expr(cur)?;
        let n = self.eval_absolute(expr, what)?;
        u32::try_from(n)
            .map_err(|_| {
                self.diags
                    .error(at, format!("{what} must fit in an unsigned 32-bit integer"))
            })
            .ok()
    }

    fn order_operand(&mut self, cur: &mut Cursor<'_>) -> Option<Order> {
        if matches!(cur.peek().kind, TokKind::Int(_)) {
            return self
                .section_number(cur, "linked section index")
                .map(Order::Index);
        }
        let (name, _) = self.expect_name(cur)?;
        // Clang uses the current section name even when several input
        // sections have that name (unique IDs or function groups).
        Some(
            if !self.in_absolute && self.section(self.cur).name == name {
                Order::Section(self.cur)
            } else {
                Order::Symbol(name)
            },
        )
    }

    pub(super) fn elf_section(
        &mut self,
        cur: &mut Cursor<'_>,
        name: Name,
        text: &str,
        span: Span,
    ) -> Option<SectionId> {
        let large = if self.target().elf_machine() == 62 && self.options.format == Format::Elf {
            large_section(text)
        } else {
            None
        };
        let builtin = large.or_else(|| builtin_section_kind(text));
        let (mut kind, mut flags) =
            builtin.unwrap_or((SectionKind::Progbits, SectionFlags::default()));
        let mut extra = if large.is_some() { SHF_X86_64_LARGE } else { 0 };
        let mut key = SectionKey::default();
        let mut comdat = false;
        let mut attached = false;
        let mut entsize = None;
        if cur.eat_punct(Punct::Comma).is_some() {
            let at = cur.peek().span;
            let s = self.expect_string(cur, "of section flags")?;
            let spec = String::from_utf8_lossy(&s);
            let inherit = spec.starts_with(['+', '-']);
            let letters = if inherit { &spec[1..] } else { &spec };
            let (mut bits, entry_size) = self.section_bits(letters, at)?;
            let clone_group = letters.contains('?');
            if clone_group && (inherit || bits & SHF_GROUP != 0) {
                self.diags.error(
                    at,
                    "ELF section flag `?` cannot be combined with `G`, `+` or `-`",
                );
                return None;
            }
            let previous = self.section(self.cur);
            if inherit && self.in_absolute {
                // The absolute counter has no section flags or group.
                // Nothing from the last real section is inherited.
                if spec.starts_with('-') {
                    bits = 0;
                }
            } else if inherit {
                let old = elf_flags(&previous.flags) | previous.elf_processor_flags;
                bits = if spec.starts_with('-') {
                    old & !bits
                } else {
                    old | bits
                };
                kind = previous.kind;
                if previous.entsize != 0 && bits & (SHF_MERGE | SHF_STRINGS) != 0 {
                    entsize = Some(previous.entsize);
                }
            }
            if clone_group && !self.in_absolute && previous.group.is_some() {
                bits |= SHF_GROUP;
            }
            key.retain = bits & SHF_GNU_RETAIN != 0;
            let written = generic_flags(bits);
            extra |= bits & !elf_flags(&written);
            // The layout of the three predefined sections is fixed unless
            // this declaration creates a distinct section of the same name.
            let mut ty = None;
            if cur.eat_punct(Punct::Comma).is_some() {
                if matches!(cur.peek().kind, TokKind::Int(_)) && written.strings && !written.merge {
                    // .section .name,"aS",2 omits the type
                } else {
                    if cur.eat_punct(Punct::At).is_none() {
                        cur.eat_punct(Punct::Percent);
                    }
                    ty = Some(self.elf_section_kind(cur)?);
                }
            }
            let sized = written.merge || entry_size || written.strings;
            if sized {
                if ty.is_some() && cur.eat_punct(Punct::Comma).is_some()
                    || ty.is_none() && !cur.at_end()
                {
                    let e = self.parse_expr(cur)?;
                    let size = self.eval_absolute(e, "section entry size")?;
                    if size <= 0 {
                        self.diags
                            .error(at, "a section needs a positive entry size");
                        return None;
                    }
                    entsize = Some(size as u64);
                } else if entsize.is_none() {
                    if written.strings && !written.merge && !entry_size {
                        entsize = Some(1);
                    } else {
                        self.diags
                            .error(at, "a section needs a positive entry size");
                        return None;
                    }
                }
            }
            if bits & SHF_LINK_ORDER != 0 {
                if cur.eat_punct(Punct::Comma).is_some() {
                    key.order = Some(self.order_operand(cur)?);
                } else if inherit
                    && !self.in_absolute
                    && self.section(self.cur).elf_processor_flags & SHF_LINK_ORDER != 0
                {
                    key.order = Some(self.section_order(self.cur));
                } else {
                    self.diags.error(at, "missing ELF link-order target");
                    return None;
                }
            }
            if written.group {
                if !self.in_absolute && (clone_group || (inherit && !cur.check_punct(Punct::Comma)))
                {
                    let previous = self.section(self.cur);
                    key.group = previous.group;
                    comdat = previous.comdat;
                    attached = previous.attached;
                } else if cur.eat_punct(Punct::Comma).is_some() {
                    let (signature, pos) = self.expect_name(cur)?;
                    self.symbols.intern(signature, pos);
                    key.group = Some(signature);
                    if cur.check_punct(Punct::Comma)
                        && let Some(n) = cur.nth(1).ident()
                    {
                        match self.interner.get(n) {
                            "comdat" | ".gnu.linkonce" => {
                                cur.advance();
                                cur.advance();
                                comdat = true;
                            }
                            "unique" => {}
                            _ => {
                                self.diags.error(
                                    cur.nth(1).span,
                                    "expected `comdat` after the group signature",
                                );
                                return None;
                            }
                        }
                    }
                }
                if key.group.is_none() {
                    self.diags.error(at, "missing ELF section group signature");
                    return None;
                }
            }
            if bits & SHF_GNU_MBIND != 0 {
                if bits & SHF_ALLOC == 0 {
                    self.diags
                        .error(at, "a GNU memory binding section must be allocatable");
                    return None;
                }
                if cur.check_punct(Punct::Comma) && matches!(cur.nth(1).kind, TokKind::Int(_)) {
                    cur.advance();
                    key.mbind = self.section_number(cur, "memory binding information")?;
                }
            }
            if cur.eat_punct(Punct::Comma).is_some() {
                let (word, pos) = self.expect_name(cur)?;
                if self.interner.get(word) != "unique" || cur.eat_punct(Punct::Comma).is_none() {
                    self.diags
                        .error(pos, "expected `unique` followed by a section ID");
                    return None;
                }
                key.unique = Some(self.section_number(cur, "unique section ID")?);
            }
            let standing =
                matches!(text, ".text" | ".data" | ".bss") && key == SectionKey::default();
            if !standing {
                flags = match builtin {
                    Some((_, b)) if !inherit => builtin_section_flags(b, written),
                    _ => written,
                };
                if let Some(t) = ty
                    && !kind.is_pointer_array()
                {
                    kind = t;
                }
            }
        }
        flags.tls &= self.options.format == Format::Elf;
        if kind.is_pointer_array() {
            entsize = Some(u64::from(
                self.target().pointer_bytes(&self.target().initial_state()),
            ));
        }
        let id = self.get_or_create_keyed_section(name, kind, flags, 1, key);
        if let Some(Order::Section(target)) = key.order {
            self.section_mut(target).explicit = true;
        }
        let section = self.section_mut(id);
        if text == ".note.GNU-stack" {
            section.flags.exec |= flags.exec;
        }
        if !section.explicit {
            section.elf_processor_flags |= extra;
            section.elf_info = key.mbind;
            if let Some(n) = entsize {
                section.entsize = n;
            }
            section.comdat = comdat;
            section.attached = attached;
            section.explicit = true;
            match key.order {
                None => {}
                Some(Order::Index(i)) => section.elf_link = i,
                Some(Order::Section(target)) => section.link_order = Some(target),
                Some(Order::Symbol(n)) => self.pending_link_order.push((id, n, span)),
            }
        }
        Some(id)
    }

    fn section_order(&self, id: SectionId) -> Order {
        let section = self.section(id);
        if let Some(target) = section.link_order {
            return Order::Section(target);
        }
        if let Some(&(_, n, _)) = self.pending_link_order.iter().find(|&&(s, _, _)| s == id) {
            return Order::Symbol(n);
        }
        Order::Index(section.elf_link)
    }

    pub(super) fn attach_to_group(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some((group, at)) = self.expect_name(cur) else {
            return true;
        };
        if let Some(old) = self.section(self.cur).group {
            self.diags.warning(
                span,
                format!(
                    "section already belongs to group `{}`",
                    self.interner.get(old)
                ),
            );
            return true;
        }
        self.symbols.intern(group, at);
        // A plain reopen still names this section. Only the output group
        // changes, not the lookup key used when the section was created.
        let section = self.cur_section();
        section.group = Some(group);
        section.flags.group = true;
        section.explicit = true;
        section.attached = true;
        true
    }

    /// Forward references to compiler-generated labels are common, in
    /// particular for __patchable_function_entries.
    pub(crate) fn finish_elf_sections(&mut self) {
        // An .attach_to_group may precede the declaration of the group.
        if self.sections.iter().any(|s| s.attached) {
            let comdat: std::collections::HashSet<_> = self
                .sections
                .iter()
                .filter(|s| s.comdat)
                .filter_map(|s| s.group)
                .collect();
            for s in &mut self.sections {
                if s.attached {
                    s.comdat = s.group.is_some_and(|g| comdat.contains(&g));
                }
            }
        }
        for (id, name, span) in std::mem::take(&mut self.pending_link_order) {
            let target = self
                .symbols
                .lookup(name)
                .and_then(|s| self.symbol_section(s))
                .or_else(|| self.sections.iter().find(|s| s.name == name).map(|s| s.id));
            match target {
                Some(s) if s != id => {
                    self.section_mut(s).explicit = true;
                    self.section_mut(id).link_order = Some(s);
                }
                _ => self.diags.error(
                    span,
                    format!(
                        "invalid ELF link-order target `{}`",
                        self.interner.get(name)
                    ),
                ),
            }
        }
    }
}
