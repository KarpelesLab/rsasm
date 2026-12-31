//! String interning.
//!
//! Mnemonics, register names, symbol names and directive names are compared
//! constantly; interning turns all of that into `u32` equality.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// An interned string. Cheap to copy, compare and hash.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(u32);

impl Name {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Name({})", self.0)
    }
}

#[derive(Default)]
pub struct Interner {
    // Both directions share one allocation per spelling. Keep the
    // interner Send + Sync for callers assembling in worker threads.
    map: HashMap<Arc<str>, Name>,
    strings: Vec<Arc<str>>,
    recent: Recent,
}

// Most tokens in instructions repeat within a few lines. A small direct
// mapped cache avoids hashing the same mnemonic and register spellings.
// It contains only indices into the append-only table. Check every hit
// against the original string, including case and any embedded NULs.
struct Recent(Box<[Option<Name>; 256]>);

impl Default for Recent {
    fn default() -> Self {
        Self(Box::new([None; 256]))
    }
}

impl Interner {
    pub fn new() -> Interner {
        Interner::default()
    }

    #[inline]
    pub fn intern(&mut self, s: &str) -> Name {
        let bytes = s.as_bytes();
        if bytes.is_empty() || bytes.len() > 16 {
            return self.intern_slow(s);
        }
        let last = bytes.len() - 1;
        let hash = usize::from(bytes[0]) * 31
            + usize::from(bytes[last]) * 17
            + usize::from(bytes[last / 2]) * 7
            + last;
        let slot = hash & 255;
        if let Some(n) = self.recent.0[slot]
            && self.get(n) == s
        {
            return n;
        }
        let n = self.intern_slow(s);
        self.recent.0[slot] = Some(n);
        n
    }

    fn intern_slow(&mut self, s: &str) -> Name {
        if let Some(&n) = self.map.get(s) {
            return n;
        }
        let n = Name(self.strings.len() as u32);
        let spelling: Arc<str> = s.into();
        self.strings.push(Arc::clone(&spelling));
        self.map.insert(spelling, n);
        n
    }

    /// Interns the lowercase form of `s`, avoiding an allocation when `s` is
    /// already lowercase (the common case for mnemonics).
    pub fn intern_lower(&mut self, s: &str) -> Name {
        if s.bytes().any(|b| b.is_ascii_uppercase()) {
            self.intern(&s.to_ascii_lowercase())
        } else {
            self.intern(s)
        }
    }

    pub fn get(&self, n: Name) -> &str {
        &self.strings[n.0 as usize]
    }

    /// Looks up an existing entry without creating one.
    pub fn lookup(&self, s: &str) -> Option<Name> {
        self.map.get(s).copied()
    }

    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interns_and_resolves() {
        let mut i = Interner::new();
        let a = i.intern("mov");
        let b = i.intern("mov");
        let c = i.intern("add");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(i.get(a), "mov");
        assert_eq!(i.get(c), "add");
        assert_eq!(i.len(), 2);
    }

    #[test]
    fn cache_collisions_preserve_all_spellings() {
        let mut i = Interner::default();
        let words = [
            "",
            "x",
            "x0",
            "X0",
            "abcde",
            "adcde",
            "a\0cde",
            "aéce",
            "very_long_symbol_name",
        ];
        let first = words.map(|s| i.intern(s));
        for (s, n) in words.into_iter().zip(first).rev() {
            assert_eq!(i.intern(s), n);
            assert_eq!(i.lookup(s), Some(n));
            assert_eq!(i.get(n), s);
        }
        assert_eq!(i.len(), words.len());
    }

    #[test]
    fn intern_lower_folds_case() {
        let mut i = Interner::new();
        assert_eq!(i.intern_lower("MOV"), i.intern_lower("mov"));
        let n = i.intern_lower("MoV");
        assert_eq!(i.get(n), "mov");
    }
}
