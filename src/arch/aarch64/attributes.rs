//! AArch64 ELF build attributes (Arm BuildAttr64, sections 4 and 5).
//! Unlike the AArch32 vendor format these subsections have two one-byte
//! header fields and no nested Tag_File record.

use crate::arch::{AsmCtx, AttrBody, AttrSection, SHT_ATTRIBUTES};
use crate::cursor::Cursor;
use crate::dwarf::push_uleb;
use crate::lexer::{Punct, TokKind};
use std::collections::BTreeMap;

const FEATURES: &str = "aeabi_feature_and_bits";
const PAUTH: &str = "aeabi_pauthabi";

#[derive(Default)]
pub(super) struct Attributes {
    sections: Vec<Subsection>,
    current: Option<usize>,
}

struct Subsection {
    name: String,
    optional: bool,
    strings: bool,
    tags: BTreeMap<u64, Value>,
}

#[derive(PartialEq)]
enum Value {
    Number(u64),
    String(Vec<u8>),
}

impl Attributes {
    pub(super) fn parse(&mut self, cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>, directive: &str) {
        let at = cur.peek().span;
        let result = if cx.format != crate::output::Format::Elf {
            Err("AArch64 build attributes require ELF output")
        } else if directive == ".aeabi_subsection" {
            self.select(cx, cur)
        } else if let Some(i) = self.current {
            self.sections[i].attribute(cx, cur)
        } else {
            Err("`.aeabi_attribute` needs a preceding `.aeabi_subsection`")
        };
        if let Err(msg) = result {
            cx.error(at, msg);
            cur.set_pos(cur.all().len());
        }
    }

    fn select(&mut self, cx: &AsmCtx<'_>, cur: &mut Cursor<'_>) -> Result<(), &'static str> {
        let name = match cur.peek().kind {
            TokKind::Ident(n) => cx.name(n),
            TokKind::Str(i) => {
                std::str::from_utf8(cx.pool.get(i)).map_err(|_| "expected a UTF-8 vendor name")?
            }
            _ => return Err("expected a build attribute subsection name"),
        };
        cur.advance();
        if name.is_empty() || name.contains('\0') {
            return Err("invalid build attribute subsection name");
        }
        let existing = self.sections.iter().position(|s| s.name == name);
        if cur.at_end() {
            self.current = Some(
                existing.ok_or("new subsections require a comprehension and a parameter type")?,
            );
            return Ok(());
        }
        let optional = keyword(cx, cur, "required", "optional")
            .ok_or("expected `, required` or `, optional`")?;
        let strings =
            keyword(cx, cur, "uleb128", "ntbs").ok_or("expected `, uleb128` or `, ntbs`")?;
        match name {
            FEATURES if !optional || strings => {
                return Err("aeabi_feature_and_bits requires optional, uleb128");
            }
            PAUTH if optional || strings => {
                return Err("aeabi_pauthabi requires required, uleb128");
            }
            _ => {}
        }
        if let Some(i) = existing {
            let section = &self.sections[i];
            if (optional, strings) != (section.optional, section.strings) {
                return Err("cannot change a build attribute subsection's header");
            }
            self.current = Some(i);
        } else {
            self.current = Some(self.sections.len());
            self.sections.push(Subsection {
                name: name.to_owned(),
                optional,
                strings,
                tags: BTreeMap::new(),
            });
        }
        Ok(())
    }

    pub(super) fn sections(&self) -> Vec<AttrSection> {
        if self.sections.is_empty() {
            return Vec::new();
        }
        let mut bytes = vec![b'A'];
        for sub in &self.sections {
            let start = bytes.len();
            bytes.extend_from_slice(&[0; 4]);
            bytes.extend_from_slice(sub.name.as_bytes());
            bytes.extend([0, sub.optional as u8, sub.strings as u8]);
            for (&tag, value) in &sub.tags {
                push_uleb(&mut bytes, tag);
                match value {
                    Value::Number(n) => push_uleb(&mut bytes, *n),
                    Value::String(s) => {
                        bytes.extend_from_slice(s);
                        bytes.push(0);
                    }
                }
            }
            let len = (bytes.len() - start) as u32;
            bytes[start..start + 4].copy_from_slice(&len.to_le_bytes());
        }
        vec![AttrSection {
            name: ".ARM.attributes",
            sh_type: SHT_ATTRIBUTES,
            sh_flags: 0,
            align: 1,
            entsize: 0,
            body: AttrBody::Bytes(bytes),
        }]
    }
}

impl Subsection {
    fn attribute(&mut self, cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Result<(), &'static str> {
        let tag = match cur.peek().kind {
            TokKind::Int(t) => t,
            TokKind::Ident(n) => match (self.name.as_str(), cx.name(n)) {
                (FEATURES, "Tag_Feature_BTI") => 0,
                (FEATURES, "Tag_Feature_PAC") | (PAUTH, "Tag_PAuth_Platform") => 1,
                (FEATURES, "Tag_Feature_GCS") | (PAUTH, "Tag_PAuth_Schema") => 2,
                _ => return Err("unknown attribute tag for this subsection"),
            },
            _ => return Err("expected a numeric or named attribute tag"),
        };
        cur.advance();
        cur.eat_punct(Punct::Comma)
            .ok_or("expected a comma before the attribute value")?;
        let value = if self.strings {
            let TokKind::Str(i) = cur.peek().kind else {
                return Err("expected a string in an NTBS subsection");
            };
            cur.advance();
            let s = cx.pool.get(i);
            if s.contains(&0) {
                return Err("an NTBS attribute cannot contain a NUL byte");
            }
            Value::String(s.to_vec())
        } else {
            let n = match cur.peek().kind {
                TokKind::Int(n) if cur.nth(1).is_eol() => {
                    cur.advance();
                    n
                }
                _ => cx
                    .expr_parser()
                    .parse(cur)
                    .and_then(|e| cx.constant(e))
                    .and_then(|n| u64::try_from(n).ok())
                    .ok_or("expected an unsigned constant in a ULEB128 subsection")?,
            };
            if self.name == FEATURES && n > 1 {
                return Err("a feature bit must be 0 or 1");
            }
            Value::Number(n)
        };
        if self.tags.get(&tag).is_some_and(|v| *v != value) {
            return Err("cannot assign different values to the same build attribute");
        }
        self.tags.insert(tag, value);
        Ok(())
    }
}

fn keyword(cx: &AsmCtx<'_>, cur: &mut Cursor<'_>, zero: &str, one: &str) -> Option<bool> {
    cur.eat_punct(Punct::Comma)?;
    let name = cx.name(cur.peek().ident()?);
    cur.advance();
    if name.eq_ignore_ascii_case(zero) {
        Some(false)
    } else {
        name.eq_ignore_ascii_case(one).then_some(true)
    }
}
