//! Code alignment for LLVM object formats and GNU as `.nops size[,control]`.
//! The directive specifies a byte count and a maximum instruction length,
//! independently of section alignment.

use super::{classic, encode};
use crate::arch::{AsmCtx, Request};
use crate::cursor::Cursor;
use crate::expr::ExprRef;
use crate::lexer::Punct;
use crate::section::FragKind;

/// LLVM uses the active code mode even inside an object of a different
/// width. Long mode allows 15-byte NOPs. In 16-bit code, LEA leaves SI
/// unchanged. The default 32-bit CPU uses single-byte NOPs.
pub(crate) fn llvm_fill(bits: u8, len: usize) -> Vec<u8> {
    let pattern: &[u8] = match bits {
        16 => &[0x8d, 0xb4, 0, 0],
        64 => &[
            0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0,
        ],
        _ => return vec![0x90; len],
    };
    let limit = pattern.len();
    let tail = len % limit;
    let mut out = Vec::with_capacity(len);
    crate::section::append_pattern(&mut out, pattern, len - tail);
    // Lengths one and two are the same in both modes. Lengths ten
    // through fourteen drop leading operand-size prefixes.
    match (bits, tail) {
        (_, 0) => {}
        (16, 3) => out.extend([0x8d, 0x74, 0]),
        (64, 10..=14) => out.extend_from_slice(&pattern[limit - tail..]),
        _ => out.extend(encode::nop_bytes(64, tail)),
    }
    out
}

/// The short patterns preserve SI/ESI and the flags. Long-mode targets
/// use the multi-byte NOP instruction instead of LEA.
#[derive(Clone, Copy, Debug)]
enum Pattern {
    Word,
    Dword,
    Qword,
    Modern,
}

impl Pattern {
    fn limit(&self) -> usize {
        match self {
            Self::Word => 5,
            Self::Dword => 8,
            Self::Qword => 9,
            Self::Modern => 11,
        }
    }

    fn single(&self, len: usize) -> Vec<u8> {
        match (self, len) {
            (_, 1) => vec![0x90],
            (Self::Word, 2) => vec![0x89, 0xf6],
            (Self::Word, 3) => vec![0x8d, 0x74, 0],
            (Self::Word, 4) => vec![0x8d, 0xb4, 0, 0],
            (Self::Word, 5) => vec![0x2e, 0x8d, 0xb4, 0, 0],
            (Self::Dword | Self::Qword, 2) => vec![0x66, 0x90],
            (Self::Dword, 3) => vec![0x8d, 0x76, 0],
            (Self::Dword, 4) => vec![0x8d, 0x74, 0x26, 0],
            (Self::Dword, 5) => vec![0x2e, 0x8d, 0x74, 0x26, 0],
            (Self::Dword, 6) => vec![0x8d, 0xb6, 0, 0, 0, 0],
            (Self::Dword, 7) => vec![0x8d, 0xb4, 0x26, 0, 0, 0, 0],
            (Self::Dword, 8) => vec![0x2e, 0x8d, 0xb4, 0x26, 0, 0, 0, 0],
            // A 32-bit write would silently clear the high half of RSI.
            (Self::Qword, 3) => vec![0x48, 0x89, 0xf6],
            (Self::Qword, 4) => vec![0x48, 0x8d, 0x76, 0],
            (Self::Qword, 5) => vec![0x48, 0x8d, 0x74, 0x26, 0],
            (Self::Qword, 6) => vec![0x2e, 0x48, 0x8d, 0x74, 0x26, 0],
            (Self::Qword, 7) => vec![0x48, 0x8d, 0xb6, 0, 0, 0, 0],
            (Self::Qword, 8) => vec![0x48, 0x8d, 0xb4, 0x26, 0, 0, 0, 0],
            (Self::Qword, 9) => vec![0x2e, 0x48, 0x8d, 0xb4, 0x26, 0, 0, 0, 0],
            (Self::Modern, 10 | 11) => {
                let mut bytes = vec![0x66; len - 9];
                bytes.push(0x2e);
                bytes.extend(encode::nop_bytes(64, 8));
                bytes
            }
            (Self::Modern, 2..=9) => encode::nop_bytes(64, len),
            _ => unreachable!("NOP size checked against the current pattern"),
        }
    }
}

/// A standalone prefix can change the address size of a following
/// multi-byte NOP. GNU as also guards prefixes emitted as raw data.
fn leading_nop(cx: &AsmCtx<'_>) -> bool {
    let section = &cx.sections[cx.section.0 as usize];
    for frag in section.frags.iter().rev() {
        match &frag.kind {
            FragKind::Align { .. } | FragKind::Org { .. } => continue,
            FragKind::X86Nops { spec, .. } => return spec.leading,
            FragKind::Bytes { variants, .. } if frag.instruction => {
                let [v] = variants.as_slice() else {
                    return false;
                };
                return !v.bytes.is_empty()
                    && v.bytes.iter().all(|b| {
                        matches!(
                            b,
                            0x26 | 0x2e | 0x36 | 0x3e | 0x64..=0x67 | 0xf0 | 0xf2 | 0xf3
                        ) || cx.state.bits == 64 && matches!(b, 0x40..=0x4f)
                    });
            }
            _ => return section.flags.exec,
        }
    }
    false
}

#[derive(Clone, Copy, Debug)]
pub struct Nops {
    pub(crate) size: ExprRef,
    pattern: Pattern,
    limit: u8,
    leading: bool,
    pre_386: bool,
}

impl Nops {
    // Match .fill's bound, including on hosts with a 32-bit usize.
    pub(crate) fn bytes(n: Option<i64>) -> Result<u64, &'static str> {
        match n {
            None => Err("`.nops` requires an absolute size"),
            Some(n) if n > 1 << 28 => Err("`.nops` would emit more than 256 MiB"),
            Some(n) => Ok(n.max(0) as u64),
        }
    }

    pub(crate) fn append(self, out: &mut Vec<u8>, mut left: usize) {
        if left == 0 {
            return;
        }
        if self.leading {
            out.push(0x90);
            left -= 1;
        }
        // GNU as jumps over long runs, then fills the skipped area with NOPs.
        // A 16-bit near jump with a 32-bit displacement requires a 386.
        let threshold = if matches!(self.pattern, Pattern::Modern) {
            7
        } else {
            2
        };
        if left / self.pattern.limit() > threshold {
            if left - 2 <= 127 {
                left -= 2;
                out.extend([0xeb, left as u8]);
            } else if !self.pre_386 {
                if matches!(self.pattern, Pattern::Word) {
                    out.push(0x66);
                    left -= 1;
                }
                left -= 5;
                out.push(0xe9);
                out.extend((left as u32).to_le_bytes());
            }
        }
        let limit = usize::from(self.limit);
        let extra = left % limit;
        if extra != 0 {
            out.extend(self.pattern.single(extra));
            left -= extra;
        }
        if left > 0 {
            crate::section::append_pattern(out, &self.pattern.single(limit), left);
        }
    }
}

pub(super) fn directive(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>, object_bits: u8) {
    let span = cur.remaining_span();
    let size = if cur.at_end() || cur.check_punct(Punct::Comma) {
        cx.exprs.int(0, span)
    } else {
        let Some(expr) = cx.expr_parser().parse(cur) else {
            return;
        };
        crate::arch::fold_differences(cx, expr)
    };
    let control = if cur.eat_punct(Punct::Comma).is_some() {
        let Some(expr) = cx.expr_parser().parse(cur) else {
            return;
        };
        let expr = crate::arch::fold_differences(cx, expr);
        let Some(value) = cx.constant(expr) else {
            cx.error(cx.exprs.span(expr), "`.nops` control must be constant");
            return;
        };
        if value < 0 {
            cx.diags.warning(span, "negative NOP control ignored");
        }
        value.max(0)
    } else {
        0
    };
    if cx.constant(size) == Some(0) {
        return;
    }
    let modern = match cx.state.cpu_features[1] {
        classic::NOP_ON => true,
        classic::NOP_OFF => false,
        _ => {
            cx.state.cpu_features[0] == classic::GENERIC64
                || object_bits == 64 && cx.state.cpu_features[0] == 0
        }
    };
    let pattern = match cx.state.bits {
        16 => Pattern::Word,
        _ if modern => Pattern::Modern,
        32 => Pattern::Dword,
        _ => Pattern::Qword,
    };
    let max = pattern.limit();
    if control > max as i64 {
        cx.error(span, format!("maximum single NOP size is {max} bytes"));
        return;
    }
    cx.requests.push(Request::X86Nops(Nops {
        size,
        pattern,
        limit: if control == 0 {
            max as u8
        } else {
            control as u8
        },
        leading: leading_nop(cx),
        pre_386: classic::pre_386(cx.state),
    }));
}
