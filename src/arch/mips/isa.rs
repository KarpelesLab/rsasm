//! File ISA and local instruction modes. The ELF header and ABI tags follow
//! the command line and .module. A .set override affects only the following
//! instructions, so the CPU stack saves it without changing the file tags.

use super::encode::Args;
use super::insn::{Def, Form};
use super::{
    FEATURE_FP64, FEATURE_FPXX, FEATURE_NO_ODD_SPREG, FEATURE_NOAT, FEATURE_SINGLE_FLOAT,
    FEATURE_SOFTFLOAT,
};
use crate::arch::{ArchState, AsmCtx, Request};
use crate::cursor::Cursor;
use crate::lexer::{Punct, TokKind};
use crate::source::Span;

// Bits 0..16 are the module options and explicit GNU floating-point ABI.
const ISA_MASK: u64 = 0x3ff << 17; // 7 bits of level, 3 bits of revision
const NAN2008: u64 = 1 << 27;
const FP32: u64 = 1 << 28;
pub(super) const MODULE_CLOSED: u64 = 1 << 29;
const LEGACY_NAN: u64 = 1 << 30;
pub(super) const NOMACRO: u64 = 1 << 31;
// The upper word uses the ELF AFL_ASE_* numbering.
const DSP: u32 = 1;
const DSPR2: u32 = 2;
const DSPR3: u32 = 0x2000;
const MDMX: u32 = 0x10;
pub(super) const MSA: u32 = 0x200;
pub(super) const CRC: u32 = 0x8000;
pub(super) const GINV: u32 = 0x20000;

#[derive(Clone, Copy, Debug)]
pub(super) struct Isa {
    pub level: u8,
    pub rev: u8,
}

impl Isa {
    pub(super) fn parse(name: &str) -> Option<Self> {
        let name = name.strip_prefix("mips")?;
        let (level, rev) = match name.split_once('r') {
            None if matches!(name, "1" | "2" | "3" | "4" | "5") => (name, "0"),
            None if matches!(name, "32" | "64") => (name, "1"),
            Some((level @ ("32" | "64"), rev @ ("1" | "2" | "3" | "5" | "6"))) => (level, rev),
            _ => return None,
        };
        Some(Self {
            level: level.parse().ok()?,
            rev: rev.parse().ok()?,
        })
    }

    fn bits(self) -> u64 {
        (u64::from(self.level) << 17) | (u64::from(self.rev) << 24)
    }

    fn from_flags(state: &ArchState, flags: u64) -> Self {
        if flags & ISA_MASK == 0 {
            return Self {
                level: state.bits,
                rev: 1,
            };
        }
        Self {
            level: ((flags >> 17) & 127) as u8,
            rev: ((flags >> 24) & 7) as u8,
        }
    }

    pub(super) fn file(state: &ArchState) -> Self {
        Self::from_flags(state, state.features)
    }

    pub(super) fn active(state: &ArchState) -> Self {
        Self::from_flags(state, state.cpu_features[0])
    }

    pub(super) fn wide(self) -> bool {
        matches!(self.level, 3..=5 | 64)
    }

    pub(super) fn elf_flags(self, state: &ArchState) -> u32 {
        let arch = match (self.level, self.rev) {
            (32, 1) => 5,
            (64, 1) => 6,
            (32, 6) => 9,
            (64, 6) => 10,
            (32, _) => 7,
            (64, _) => 8,
            (n, _) => u32::from(n - 1),
        };
        let mut flags = arch << 28;
        if self.wide() && state.bits == 32 {
            flags |= 0x100; // EF_MIPS_32BITMODE
        }
        if self.rev == 6 || state.features & NAN2008 != 0 {
            flags |= 0x400; // EF_MIPS_NAN2008
        }
        if ases(state.features) & MDMX != 0 {
            flags |= 0x0800_0000;
        }
        flags
    }

    pub(super) fn fp64(self, flags: u64) -> bool {
        if flags & (FP32 | FEATURE_FPXX) != 0 {
            return false;
        }
        flags & FEATURE_FP64 != 0
            || self.rev == 6
            || (ases(flags) & MSA != 0 && (self.wide() || self.rev >= 2))
    }

    pub(super) fn supports(self, cx: &mut AsmCtx<'_>, a: &Args<'_>, def: &Def) -> Option<()> {
        let name = a.mnemonic;
        let flags = cx.state.cpu_features[0];
        if def.form == Form::Crc && ases(flags) & CRC == 0 {
            cx.error(a.span, "CRC instructions require the crc extension");
            return None;
        }
        if matches!(name, "ginvi" | "ginvt") && ases(flags) & GINV == 0 {
            cx.error(a.span, "global invalidation requires the ginv extension");
            return None;
        }
        let mut allowed = true;
        if self.level == 1 {
            allowed = !matches!(def.form, Form::Trap | Form::RsImm | Form::Sync)
                && !matches!(
                    name,
                    "ll" | "sc"
                        | "ldc1"
                        | "sdc1"
                        | "beql"
                        | "bnel"
                        | "blezl"
                        | "bgtzl"
                        | "bltzl"
                        | "bgezl"
                        | "bltzall"
                        | "bgezall"
                        | "bc1fl"
                        | "bc1tl"
                )
                && !matches!(
                    name.split('.').next(),
                    Some("sqrt" | "round" | "trunc" | "ceil" | "floor")
                );
        }
        if self.level < 3 && name == "eret" {
            allowed = false;
        }
        if self.level < 4
            && (matches!(name, "movz" | "movn")
                || matches!(def.form, Form::RdRsCc | Form::FdFsCc | Form::FdFsRt)
                || a.ops.iter().any(|op| op.fcc().is_some()))
        {
            allowed = false;
        }
        // COP1X arrived in MIPS IV (unaligned memory forms in MIPS V),
        // MIPS64 and MIPS32r2, and was removed in release 6.
        if matches!(
            def.form,
            Form::FdIndexed | Form::FsIndexed | Form::Prefx | Form::FdFrFsFt
        ) && (self.level < 4
            || (self.level == 4 && matches!(name, "luxc1" | "suxc1"))
            || (self.level == 32 && self.rev < 2)
            || self.rev == 6)
        {
            allowed = false;
        }
        if self.rev == 0
            && (matches!(name, "madd" | "maddu" | "msub" | "msubu")
                || (def.form == Form::RtRdSel && a.ops.len() == 3))
        {
            allowed = false;
        }
        // A bare target keeps the historical permissive handling of
        // rdhwr. An explicit ISA, including r1, requests strict checks.
        if flags & ISA_MASK != 0 && self.rev < 2 && name == "rdhwr" {
            allowed = false;
        }
        if self.rev == 6
            && (matches!(
                def.form,
                Form::RsRt
                    | Form::Rd
                    | Form::RsImm
                    | Form::CcOff
                    | Form::CcFsFt
                    | Form::RdRsCc
                    | Form::FdFsCc
                    | Form::FdFsRt
            ) || matches!(
                name,
                "mthi"
                    | "mtlo"
                    | "movz"
                    | "movn"
                    | "addi"
                    | "daddi"
                    | "lwl"
                    | "lwr"
                    | "swl"
                    | "swr"
                    | "ldl"
                    | "ldr"
                    | "sdl"
                    | "sdr"
                    | "bltzal"
                    | "bgezal"
                    | "bltzall"
                    | "bgezall"
                    | "beql"
                    | "bnel"
                    | "blezl"
                    | "bgtzl"
                    | "bltzl"
                    | "bgezl"
                    | "jalx"
            ))
        {
            allowed = false;
        }
        if !allowed {
            cx.error(
                a.span,
                format!("`{name}` is unavailable for the selected MIPS ISA"),
            );
            return None;
        }
        if flags & FEATURE_SOFTFLOAT != 0
            && matches!(
                def.form,
                Form::CcOff
                    | Form::CcFsFt
                    | Form::RdRsCc
                    | Form::FdFsCc
                    | Form::FdFsRt
                    | Form::FdFrFsFt
                    | Form::FdIndexed
                    | Form::FsIndexed
                    | Form::Prefx
                    | Form::FdFsFt
                    | Form::FdFs
                    | Form::FtMem
                    | Form::RtFs
            )
        {
            cx.error(
                a.span,
                format!("`{name}` is unavailable in soft-float mode"),
            );
            return None;
        }
        if flags & FEATURE_SINGLE_FLOAT != 0 && def.wide_fprs != 0 {
            cx.error(
                a.span,
                format!("`{name}` needs more than a single-precision FPU"),
            );
            return None;
        }
        Some(())
    }
}

pub(super) fn wide_fprs(state: &ArchState) -> bool {
    let flags = state.cpu_features[0];
    flags & (FP32 | FEATURE_FPXX) == 0 && (state.bits == 64 || Isa::active(state).fp64(flags))
}

pub(super) fn wide_addresses(state: &ArchState) -> bool {
    Isa::active(state).wide() && state.cpu_features[1] == 0
}

pub(super) fn ases(flags: u64) -> u32 {
    (flags >> 32) as u32
}

fn ase(name: &str) -> Option<u32> {
    Some(match name {
        "dsp" => DSP,
        "dspr2" => DSP | DSPR2,
        "dspr3" => DSP | DSPR2 | DSPR3,
        "eva" => 4,
        "mcu" => 8,
        "mdmx" => MDMX,
        "mips3d" => 0x20,
        "mt" => 0x40,
        "smartmips" => 0x80,
        "virt" => 0x100,
        "msa" => MSA,
        "xpa" => 0x1000,
        "crc" => CRC,
        "ginv" => GINV,
        "loongson-mmi" => 0x40000,
        "loongson-cam" => 0x80000,
        "loongson-ext" => 0x100000,
        "loongson-ext2" => 0x300000,
        _ => return None,
    })
}

pub(super) fn option(state: &mut ArchState, word: &str, file: bool) -> Result<(), String> {
    let wide = state.bits == 64;
    let fp_mode = FP32 | FEATURE_FP64 | FEATURE_FPXX;
    let (mask, set) = match word {
        "noat" if !file => (FEATURE_NOAT, FEATURE_NOAT),
        "at" if !file => (FEATURE_NOAT, 0),
        "nomacro" if !file => (NOMACRO, NOMACRO),
        "macro" if !file => (NOMACRO, 0),
        "mips0" | "arch=default" if !file => (ISA_MASK, state.features & ISA_MASK),
        "nomips16" | "nomicromips" => return Ok(()),
        "fp=32" | "fp=xx" | "nooddspreg" if wide && file => {
            return Err(format!("`.module {word}` requires the o32 ABI"));
        }
        "fp=32" => (fp_mode, FP32),
        "fp=64" => (fp_mode, FEATURE_FP64),
        "fp=xx" => (fp_mode, FEATURE_FPXX | FEATURE_NO_ODD_SPREG),
        "softfloat" => (FEATURE_SOFTFLOAT, FEATURE_SOFTFLOAT),
        "hardfloat" => (FEATURE_SOFTFLOAT, 0),
        "singlefloat" => (FEATURE_SINGLE_FLOAT, FEATURE_SINGLE_FLOAT),
        "doublefloat" => (FEATURE_SINGLE_FLOAT, 0),
        "oddspreg" => (FEATURE_NO_ODD_SPREG, 0),
        "nooddspreg" => (FEATURE_NO_ODD_SPREG, FEATURE_NO_ODD_SPREG),
        "gp=32" | "gp=64" if file && (word == "gp=64") != wide => {
            return Err(format!("`{word}` conflicts with the MIPS ABI"));
        }
        "gp=32" | "gp=64" => {
            if !file {
                state.cpu_features[1] = u64::from(word == "gp=32");
            }
            return Ok(());
        }
        "nan=2008" if file => (LEGACY_NAN | NAN2008, NAN2008),
        "nan=legacy" if file => (LEGACY_NAN | NAN2008, LEGACY_NAN),
        _ => {
            if let Some(isa) = Isa::parse(word.strip_prefix("arch=").unwrap_or(word)) {
                if file && wide && !isa.wide() {
                    return Err(format!(
                        "`{word}` lacks the 64-bit registers required by the ABI"
                    ));
                }
                (ISA_MASK, isa.bits())
            } else if let Some(bits) = ase(word) {
                (0, u64::from(bits) << 32)
            } else if let Some(bits) = word.strip_prefix("no").and_then(ase) {
                let clear = match word {
                    "nodsp" | "nodspr2" | "nodspr3" => DSP | DSPR2 | DSPR3,
                    "noloongson-ext" => 0x300000,
                    _ => bits,
                };
                (u64::from(clear) << 32, 0)
            } else {
                return Err(format!("`{word}` is not an option of the MIPS backend"));
            }
        }
    };
    if file {
        let flags = (state.features & !mask) | set;
        let isa = Isa::from_flags(state, flags);
        if isa.rev == 6 && flags & (FP32 | LEGACY_NAN) != 0 {
            return Err("MIPS release 6 requires NaN2008 and does not support fp=32".into());
        }
        if isa.level == 1 && flags & FEATURE_FPXX != 0 {
            return Err("fp=xx requires ldc1 and sdc1".into());
        }
        state.features = flags;
    }
    let local = (state.cpu_features[0] & !mask) | set;
    if !file && Isa::from_flags(state, local).rev == 6 && local & FP32 != 0 {
        return Err("MIPS release 6 does not support fp=32".into());
    }
    state.cpu_features[0] = local;
    Ok(())
}

pub(super) fn directive(cx: &mut AsmCtx<'_>, name: &str, cur: &mut Cursor<'_>) -> bool {
    let first = cur.peek();
    let mut word = if name == ".nan" {
        "nan=".to_owned()
    } else {
        String::new()
    };
    let read = |cx: &AsmCtx<'_>, cur: &mut Cursor<'_>, word: &mut String| {
        match cur.peek().kind {
            TokKind::Ident(id) => word.push_str(&cx.name(id).to_ascii_lowercase()),
            TokKind::Int(n) => word.push_str(&n.to_string()),
            _ => return false,
        }
        cur.advance();
        true
    };
    if !read(cx, cur, &mut word) {
        cx.error(first.span, format!("`{name}` needs an option"));
        return true;
    }
    if cur.eat_punct(Punct::Eq).is_some() {
        word.push('=');
        if !read(cx, cur, &mut word) {
            cx.error(cur.peek().span, "expected a value after `=`");
            return true;
        }
    }
    while cur.eat_punct(Punct::Minus).is_some() {
        word.push('-');
        if !read(cx, cur, &mut word) {
            cx.error(cur.peek().span, "expected an extension name after `-`");
            return true;
        }
    }
    apply_directive(cx, name, &word, first.span);
    true
}

fn apply_directive(cx: &mut AsmCtx<'_>, name: &str, word: &str, span: Span) {
    if name == ".module" && cx.state.features & MODULE_CLOSED != 0 {
        cx.error(
            span,
            "`.module` must precede .set options and MIPS instructions",
        );
        return;
    }
    if name == ".set" {
        cx.state.features |= MODULE_CLOSED;
        match word {
            "push" => return cx.requests.push(Request::PushCpu(usize::MAX)),
            "pop" => return cx.requests.push(Request::PopCpu),
            // An explicit reorder state can bracket non-code declarations
            // between functions. The next instruction must be noreorder.
            "reorder" => {
                cx.state.cpu_features[2] = 1;
                return;
            }
            "noreorder" => {
                cx.state.cpu_features[2] = 0;
                cx.state.features |= super::FEATURE_NOREORDER;
                return;
            }
            _ => {}
        }
    }
    if let Err(msg) = option(cx.state, word, name != ".set") {
        cx.error(span, msg);
    }
}
