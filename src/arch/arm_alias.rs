//! GNU Arm register aliases, shared by the A32/T32 and A64 parsers.
//!
//! Resolve these only when looking up a register. Replacing identifiers in
//! the input stream would also rename labels and symbols in expressions.

use super::AsmCtx;
use crate::assembler::Assembler;
use crate::intern::Name;
use crate::lexer::Token;
use crate::source::Span;
use std::borrow::Cow;
use std::collections::HashMap;

/// A removed procedure-call alias must stay hidden even when a subsequent
/// user definition of the same name goes out of scope.
pub(crate) type Aliases = HashMap<String, Option<String>>;

fn register(arch: &str, name: &str) -> bool {
    if name.contains('.') {
        return false;
    }
    match arch {
        #[cfg(feature = "aarch64")]
        "aarch64" => {
            super::aarch64::is_register(name)
                || matches!(name, "za" | "zt0")
                || name.strip_prefix("pn").is_some_and(|s| numbered(s, 16))
                || name.strip_prefix('v').is_some_and(|s| numbered(s, 32))
                || name
                    .strip_prefix("za")
                    .is_some_and(|s| numbered(s.strip_suffix(['h', 'v']).unwrap_or(s), 16))
        }
        #[cfg(feature = "arm")]
        "arm" | "thumb" => {
            super::arm::is_register(name) || super::arm::operand::vec_register(name).is_some()
        }
        _ => false,
    }
}

#[cfg(feature = "aarch64")]
fn numbered(s: &str, count: u8) -> bool {
    (s.len() == 1 || s.len() == 2 && !s.starts_with('0'))
        && s.bytes().all(|c| c.is_ascii_digit())
        && s.parse::<u8>().is_ok_and(|n| n < count)
}

impl Assembler {
    pub(crate) fn arm_req(&mut self, name: Name, span: Span, args: &[Token]) {
        let [arg] = args else {
            self.diags.error(span, "expected one register after .req");
            return;
        };
        let Some(target) = arg.ident() else {
            self.diags.error(arg.span, "expected a register after .req");
            return;
        };
        let arch = self.arch.name();
        let map = self.arm_aliases.entry(arch).or_default();
        let name = self.interner.get(name).to_ascii_lowercase();
        let target = self.interner.get(target).to_ascii_lowercase();
        let value = match map.get(&target) {
            Some(Some(reg)) => reg.clone(),
            None if register(arch, &target) => target,
            _ => {
                self.diags.warning(
                    arg.span,
                    format!("unknown register `{target}`, ignoring .req"),
                );
                return;
            }
        };
        if map.get(&name).and_then(Option::as_ref) == Some(&value) {
            return;
        }
        if map
            .get(&name)
            .map_or_else(|| register(arch, &name), Option::is_some)
        {
            self.diags
                .warning(span, format!("ignoring redefinition of register `{name}`"));
            return;
        }
        map.insert(name, Some(value));
    }

    pub(crate) fn arm_unreq(&mut self, span: Span, args: &[Token]) {
        let [tok] = args else {
            self.diags.error(span, "expected one alias after .unreq");
            return;
        };
        let Some(name) = tok.ident() else {
            self.diags
                .error(tok.span, "expected a register alias after .unreq");
            return;
        };
        let arch = self.arch.name();
        let map = self.arm_aliases.entry(arch).or_default();
        let name = self.interner.get(name).to_ascii_lowercase();
        if arch == "aarch64"
            && matches!(name.as_str(), "ip0" | "ip1" | "lr" | "fp")
            && !matches!(map.get(&name), Some(None))
        {
            map.insert(name, None);
        } else if !matches!(map.get(&name), Some(Some(_))) {
            self.diags
                .error(tok.span, format!("unknown register alias `{name}`"));
        } else {
            map.remove(&name);
        }
    }
}

impl AsmCtx<'_> {
    /// Return the lower-case register spelling. Keep an arrangement or
    /// element type on the use, e.g. `acc.4s` after `acc .req v3`.
    pub(crate) fn arm_register(&self, n: Name) -> Cow<'_, str> {
        let s = self.name(n);
        let lower = if s.bytes().any(|c| c.is_ascii_uppercase()) {
            Cow::Owned(s.to_ascii_lowercase())
        } else {
            Cow::Borrowed(s)
        };
        if let Some(aliases) = self.arm_aliases {
            let (base, suffix) = lower.split_once('.').unwrap_or((&lower, ""));
            if let Some(value) = aliases.get(&*lower) {
                return Cow::Borrowed(value.as_deref().unwrap_or(""));
            }
            if !suffix.is_empty()
                && let Some(Some(reg)) = aliases.get(base)
            {
                return Cow::Owned(format!("{reg}.{suffix}"));
            }
        }
        lower
    }
}
