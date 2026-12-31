//! RISC-V ISA strings and local extension changes.
//!
//! A file ISA (the ELF architecture tag) and the currently enabled
//! instructions can differ inside an `.option arch` region. Keep the
//! latter in the same three words as the PIC and relaxation options, so
//! `.option push` copies them together. Versions affect the file tag,
//! and I before 2.1 implies Zicsr and Zifencei.

use super::isa_data::{Ext, IMPLIES, ISA, PROFILES};
use crate::arch::{ArchState, AsmCtx};
use crate::cursor::Cursor;
use crate::lexer::{Punct, TokKind};
use Ext::*;
use std::fmt::Write;

pub(super) const PIC: u64 = 1 << 63;
pub(super) const RELAX: u64 = 1 << 62;
const OLD_I: u64 = 1 << 61;
const OPTIONS: u64 = PIC | RELAX;
const _: () = assert!(ISA.len() <= 184);

// ArchState::used records facts that survive an .option pop.
const RVC: u64 = 1;
const RVE: u64 = 8;
const TSO: u64 = 16;
pub(super) const STARTED: u64 = 1 << 32;

type Version = (u32, u32);
type Set = [u64; 3];

pub(super) fn name(ext: Ext) -> &'static str {
    ISA[ext as usize].1
}

fn lookup(word: &str) -> Result<Ext, String> {
    ISA.iter()
        .find(|entry| entry.1 == word)
        .map(|entry| entry.0)
        .ok_or_else(|| format!("unknown RISC-V extension `{word}`"))
}

fn contains(set: &Set, ext: Ext) -> bool {
    set[ext as usize / 64] & (1 << (ext as usize % 64)) != 0
}

fn set_ext(set: &mut Set, ext: Ext, on: bool) {
    let word = &mut set[ext as usize / 64];
    let bit = 1 << (ext as usize % 64);
    if on {
        *word |= bit;
    } else {
        *word &= !bit;
    }
}

pub(super) fn has(state: &ArchState, ext: Ext) -> bool {
    contains(&state.cpu_features, ext)
}

/// Apply implications to a fixed point. For instance V brings in D by
/// way of Zve64d, after which C can also bring in Zcd.
fn expand(set: &mut Set, xlen: u8) {
    if set[2] & OLD_I != 0 {
        set_ext(set, Zicsr, true);
        set_ext(set, Zifencei, true);
    }
    loop {
        let before = *set;
        for &(ext, implied) in IMPLIES {
            if contains(set, ext) {
                for &dep in implied {
                    set_ext(set, dep, true);
                }
            }
        }
        if xlen == 32 && contains(set, F) && (contains(set, C) || contains(set, Zce)) {
            set_ext(set, Zcf, true);
        }
        if contains(set, D) && contains(set, C) {
            set_ext(set, Zcd, true);
        }
        if before == *set {
            break;
        }
    }
    // G is shorthand for a list. Keeping G set would add back any
    // member subsequently removed by .option arch.
    set_ext(set, G, false);
}

fn check(set: &Set, xlen: u8) -> Result<(), String> {
    for (a, b) in [(E, H), (F, Zfinx), (Zcmp, Zcd), (Zcmt, Zcd), (Zclsd, Zcf)] {
        if contains(set, a) && contains(set, b) {
            return Err(format!(
                "RISC-V extensions `{}` and `{}` conflict",
                name(a),
                name(b)
            ));
        }
    }
    let unsupported: &[Ext] = if xlen == 32 {
        &[Ssnpm, Smnpm, Smmpm, Sspm, Supm]
    } else {
        &[Zcf, Zilsd, Zclsd]
    };
    for &ext in unsupported {
        if contains(set, ext) {
            return Err(format!("RV{xlen} does not support `{}`", name(ext)));
        }
    }
    if contains(set, Zvl32b) && !contains(set, Zve32x) {
        return Err("vector length extensions require V or Zve".into());
    }
    Ok(())
}

pub(super) struct Isa {
    set: Set,
    versions: [Option<Version>; ISA.len()],
}

impl Isa {
    pub(super) fn parse(text: &str, xlen: u8) -> Result<Self, String> {
        if !text
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        {
            return Err(format!(
                "invalid RISC-V ISA string `{text}` (use lowercase letters)"
            ));
        }
        let profile;
        let text = if let Some(&(name, base)) = PROFILES.iter().find(|(n, _)| text.starts_with(n)) {
            let extra = &text[name.len()..];
            if !extra.is_empty() && !extra.starts_with('_') {
                return Err("a profile needs an underscore before extra extensions".into());
            }
            profile = format!("{base}{extra}");
            &profile
        } else {
            text
        };
        let tail = match xlen {
            32 => text.strip_prefix("rv32"),
            _ => text.strip_prefix("rv64"),
        }
        .ok_or_else(|| format!("expected an rv{xlen} ISA for this target, got `{text}`"))?;
        if !tail.starts_with(['i', 'e', 'g']) {
            return Err("a RISC-V ISA must start with the I, E or G base".into());
        }
        let mut isa = Self {
            set: [0; 3],
            versions: [None; ISA.len()],
        };
        for part in tail.split('_') {
            if part.is_empty() {
                return Err("expected a RISC-V extension after `_`".into());
            }
            let mut rest = part;
            while !rest.is_empty() {
                let (ext, ver, next) = parse_extension(rest)?;
                if matches!(ext, I | E | G) && isa.set != [0; 3] {
                    return Err(format!("misplaced RISC-V base `{}`", name(ext)));
                }
                if contains(&isa.set, ext)
                    && isa.versions[ext as usize].is_some()
                    && ver.is_some()
                    && isa.versions[ext as usize] != ver
                {
                    return Err(format!(
                        "conflicting versions of RISC-V extension `{}`",
                        name(ext)
                    ));
                }
                if let Some(v) = ver {
                    if ext == I && v < (2, 1) {
                        isa.set[2] |= OLD_I;
                    }
                    if ext == Q && v < (2, 2) && xlen == 32 {
                        return Err("RV32 requires Q version 2.2 or later".into());
                    }
                    isa.versions[ext as usize] = Some(v);
                }
                set_ext(&mut isa.set, ext, true);
                rest = next;
            }
        }
        expand(&mut isa.set, xlen);
        check(&isa.set, xlen)?;
        Ok(isa)
    }

    pub(super) fn canonical(&self, xlen: u8) -> String {
        let mut result = format!("rv{xlen}");
        for &(ext, name, default) in ISA {
            if !contains(&self.set, ext) || ext == I && contains(&self.set, E) {
                continue;
            }
            if !matches!(ext, I | E) {
                result.push('_');
            }
            let (major, minor) = self.versions[ext as usize].unwrap_or(default);
            write!(result, "{name}{major}p{minor}").unwrap();
        }
        result
    }

    pub(super) fn select(&self, state: &mut ArchState, command_line: bool) {
        if command_line {
            // Repeated -march options select the last one. A source
            // directive, by contrast, cannot clear a file-wide flag.
            state.used &= !(RVC | TSO);
        }
        apply(state, self.set);
    }
}

/// Parse one single-letter extension or the final multi-letter extension
/// in a field. A digit inside a name (Zve32x) is distinct from a trailing
/// version (Zve32x1p0). Callers pass ASCII only.
fn parse_extension(text: &str) -> Result<(Ext, Option<Version>, &str), String> {
    let multi = text.starts_with(['s', 'z', 'x']);
    let n = if multi {
        let stem = text.trim_end_matches(|c: char| c.is_ascii_digit());
        if let Some(prefix) = stem.strip_suffix('p')
            && prefix.ends_with(|c: char| c.is_ascii_digit())
        {
            prefix.trim_end_matches(|c: char| c.is_ascii_digit()).len()
        } else {
            stem.len()
        }
    } else {
        1
    };
    let (word, mut tail) = text.split_at(n);
    let ext = lookup(word)?;
    let mut ver = None;
    if tail.starts_with(|c: char| c.is_ascii_digit()) {
        let major = number(&mut tail)?;
        let minor = if let Some(after) = tail.strip_prefix('p') {
            tail = after;
            number(&mut tail)?
        } else {
            0
        };
        ver = Some((major, minor));
    }
    if multi && !tail.is_empty() {
        return Err(format!("invalid RISC-V extension `{text}`"));
    }
    Ok((ext, ver, tail))
}

fn number(text: &mut &str) -> Result<u32, String> {
    let n = text.bytes().take_while(u8::is_ascii_digit).count();
    let (digits, tail) = text.split_at(n);
    *text = tail;
    digits
        .parse()
        .map_err(|_| "invalid RISC-V extension version".into())
}

fn apply(state: &mut ArchState, mut set: Set) {
    set[2] |= state.cpu_features[2] & OPTIONS;
    state.cpu_features = set;
    if has(state, Zca) {
        state.used |= RVC;
    }
    if has(state, Ztso) {
        state.used |= TSO;
    }
}

/// GNU as records the E register convention when assembly starts.
/// The float ABI is finalized after the last instruction.
pub(super) fn start(state: &mut ArchState) {
    if state.used & STARTED == 0 {
        if has(state, E) && !has(state, D) {
            state.used |= RVE;
        }
        state.used |= STARTED;
    }
}

pub(super) fn elf_flags(state: &ArchState) -> u32 {
    let abi = if has(state, Q) {
        6
    } else if has(state, D) {
        4
    } else if has(state, E) {
        8
    } else {
        0
    };
    (state.used & (RVC | RVE | TSO)) as u32 | abi
}

/// The default target accepts FENCE.I as it has historically, while the
/// default object tag follows GNU -march=rv{32,64}imafdc. An explicit ISA
/// uses precisely its named and implied extensions.
pub(super) fn default_set(xlen: u8) -> Set {
    let mut set = [0, 0, RELAX];
    for ext in [I, M, A, F, D, C, Zifencei] {
        set_ext(&mut set, ext, true);
    }
    expand(&mut set, xlen);
    set
}

pub(super) fn rvc(state: &mut ArchState, enable: bool) -> Result<(), String> {
    let mut set = state.cpu_features;
    if enable {
        set_ext(&mut set, C, true);
        expand(&mut set, state.bits);
        check(&set, state.bits)?;
    } else {
        // Unlike removing only C, norvc disables all compressed subsets.
        for ext in [C, Zca, Zcb, Zcd, Zce, Zcf, Zcmp, Zcmt, Zcmop, Zclsd] {
            set_ext(&mut set, ext, false);
        }
    }
    apply(state, set);
    Ok(())
}

pub(super) fn option(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Result<(), String> {
    if cur.eat_punct(Punct::Comma).is_none() {
        return Err("expected a comma and an ISA after `.option arch`".into());
    }
    if let TokKind::Ident(n) = cur.peek().kind {
        cur.advance();
        if !cur.at_end() {
            return Err("unexpected operand after RISC-V ISA string".into());
        }
        let isa = Isa::parse(cx.name(n), cx.state.bits)?;
        isa.select(cx.state, false);
        return Ok(());
    }
    let mut set = cx.state.cpu_features;
    loop {
        let add = match cur.advance().kind {
            TokKind::Punct(Punct::Plus) => true,
            TokKind::Punct(Punct::Minus) => false,
            _ => return Err("expected a RISC-V ISA string or a +extension or -extension".into()),
        };
        let TokKind::Ident(n) = cur.advance().kind else {
            return Err("expected a RISC-V extension name".into());
        };
        let text = cx.name(n);
        if text.is_empty() || !text.is_ascii() {
            return Err(format!("invalid RISC-V extension `{text}`"));
        }
        let (ext, version, tail) = parse_extension(text)?;
        if matches!(ext, E | I | G) || !tail.is_empty() || (!add && version.is_some()) {
            return Err(format!("invalid RISC-V extension change `{text}`"));
        }
        if ext == Q && cx.state.bits == 32 && version.is_some_and(|v| v < (2, 2)) {
            return Err("RV32 requires Q version 2.2 or later".into());
        }
        set_ext(&mut set, ext, add);
        expand(&mut set, cx.state.bits);
        if !add && contains(&set, ext) {
            return Err(format!(
                "cannot remove `{text}` while another extension requires it"
            ));
        }
        if cur.eat_punct(Punct::Comma).is_none() {
            break;
        }
    }
    if !cur.at_end() {
        return Err("expected a comma between RISC-V extension changes".into());
    }
    check(&set, cx.state.bits)?;
    apply(cx.state, set);
    Ok(())
}
