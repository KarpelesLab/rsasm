//! ARM64 unwind codes from Microsoft's ARM64 exception handling ABI.
//! Keep byte offsets and architectural register numbers until encoding.
//! The packed form needs the same values before scaling and biasing.
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::lexer::Punct;
use crate::source::Span;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Register {
    X(u8),
    D(u8),
    Q(u8),
    Z(u8),
    P(u8),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Op {
    Alloc(u32),
    FpLr {
        pre: bool,
        offset: u16,
    },
    Save {
        reg: Register,
        pair: bool,
        pre: bool,
        offset: u16,
    },
    LrPair {
        reg: u8,
        offset: u16,
    },
    SaveAny {
        reg: Register,
        pair: bool,
        pre: bool,
        scaled: u8,
    },
    AllocZ(u8),
    SaveSve {
        reg: Register,
        offset: u8,
    },
    SetFp,
    AddFp(u8),
    Nop,
    SaveNext,
    Special(u8),
    PacSignLr,
}

use Op::*;
use Register::*;

impl Assembler {
    fn arm64_unwind_reg(&mut self, cur: &mut Cursor<'_>) -> Option<Register> {
        let (name, span) = self.expect_name(cur)?;
        let lower = self.interner.get(name).to_ascii_lowercase();
        let parsed = match lower.as_str() {
            "fp" => Some(X(29)),
            "lr" => Some(X(30)),
            _ => lower
                .get(1..)
                .and_then(|n| n.parse::<u8>().ok())
                .and_then(|reg| {
                    Some(match lower.as_bytes()[0] {
                        b'x' if reg <= 30 => X(reg),
                        b'd' if reg <= 31 => D(reg),
                        b'q' if reg <= 31 => Q(reg),
                        b'z' if reg <= 31 => Z(reg),
                        b'p' if reg <= 15 => P(reg),
                        _ => return None,
                    })
                }),
        };
        if parsed.is_none() {
            self.diags
                .error(span, format!("invalid ARM64 unwind register `{lower}`"));
            return None;
        }
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags
                .error(span, "expected a comma and an unwind offset");
            return None;
        }
        parsed
    }

    /// Reject out-of-range or unaligned operands before scaling. Several
    /// directives encode the number of slots minus one for a pre-indexed save.
    fn arm64_unwind_offset(
        &mut self,
        cur: &mut Cursor<'_>,
        name: &str,
        unit: i64,
        min: i64,
        max: i64,
    ) -> Option<u32> {
        let at = cur.peek().span;
        let n = self.seh_number(cur, name)?;
        if !(min..=max).contains(&n) || n % unit != 0 {
            let multiple = if unit == 1 {
                String::new()
            } else {
                format!("a multiple of {unit} ")
            };
            self.diags.error(
                at,
                format!("`{name}` expects {multiple}in the range {min} to {max}"),
            );
            return None;
        }
        Some(n as u32)
    }

    pub(super) fn arm64_unwind_op(
        &mut self,
        name: &str,
        cur: &mut Cursor<'_>,
        span: Span,
    ) -> Option<Op> {
        let pre = name.ends_with("_x");
        let reg_at = cur.peek().span;
        Some(match name {
            ".seh_stackalloc" => Alloc(self.arm64_unwind_offset(cur, name, 16, 16, 0x0fff_fff0)?),
            ".seh_save_r19r20_x" => Save {
                reg: X(19),
                pair: true,
                pre: true,
                offset: self.arm64_unwind_offset(cur, name, 8, 8, 248)? as u16,
            },
            ".seh_save_fplr" | ".seh_save_fplr_x" => FpLr {
                pre,
                offset: self.arm64_unwind_offset(
                    cur,
                    name,
                    8,
                    if pre { 8 } else { 0 },
                    if pre { 512 } else { 504 },
                )? as u16,
            },
            ".seh_save_reg" | ".seh_save_reg_x" | ".seh_save_regp" | ".seh_save_regp_x"
            | ".seh_save_freg" | ".seh_save_freg_x" | ".seh_save_fregp" | ".seh_save_fregp_x" => {
                let pair = name.contains("regp");
                let reg = self.arm64_unwind_reg(cur)?;
                let valid = match (name.starts_with(".seh_save_f"), reg) {
                    (false, X(n)) => (19..=30 - u8::from(pair)).contains(&n),
                    (true, D(n)) => (8..=15 - u8::from(pair)).contains(&n),
                    _ => false,
                };
                if !valid {
                    let range = match (name.starts_with(".seh_save_f"), pair) {
                        (true, true) => "d8 to d14",
                        (true, false) => "d8 to d15",
                        (false, true) => "x19 to x29",
                        (false, false) => "x19 to x30",
                    };
                    self.diags.error(
                        reg_at,
                        format!("`{name}` expects a register in the range {range}"),
                    );
                    return None;
                }
                let max = if !pre {
                    504
                } else if pair {
                    512
                } else {
                    256
                };
                let offset =
                    self.arm64_unwind_offset(cur, name, 8, if pre { 8 } else { 0 }, max)? as u16;
                if pair && reg == X(29) {
                    FpLr { pre, offset }
                } else {
                    Save {
                        reg,
                        pair,
                        pre,
                        offset,
                    }
                }
            }
            ".seh_save_lrpair" => {
                let X(reg @ (19 | 21 | 23 | 25 | 27 | 29)) = self.arm64_unwind_reg(cur)? else {
                    self.diags.error(
                        reg_at,
                        "expected an odd register from x19 to x29 to pair with lr",
                    );
                    return None;
                };
                LrPair {
                    reg,
                    offset: self.arm64_unwind_offset(cur, name, 8, 0, 504)? as u16,
                }
            }
            ".seh_save_any_reg"
            | ".seh_save_any_reg_x"
            | ".seh_save_any_reg_p"
            | ".seh_save_any_reg_px" => {
                let pre = name.ends_with('x');
                let pair = name.contains("_p");
                let reg = self.arm64_unwind_reg(cur)?;
                if !matches!(reg, X(_) | D(_) | Q(_))
                    || (pair && matches!(reg, X(30) | D(31) | Q(31)))
                {
                    self.diags.error(
                        reg_at,
                        "expected an x, d or q register with room for the requested save",
                    );
                    return None;
                }
                let unit = if pair || pre || matches!(reg, Q(_)) {
                    16
                } else {
                    8
                };
                let first = i64::from(pre) * unit;
                let n = self.arm64_unwind_offset(cur, name, unit, first, first + 63 * unit)?;
                SaveAny {
                    reg,
                    pair,
                    pre,
                    scaled: (n / unit as u32) as u8 - u8::from(pre),
                }
            }
            ".seh_allocz" => AllocZ(self.arm64_unwind_offset(cur, name, 1, 0, 255)? as u8),
            ".seh_save_zreg" | ".seh_save_preg" => {
                let reg = self.arm64_unwind_reg(cur)?;
                if !matches!(
                    (name, reg),
                    (".seh_save_zreg", Z(8..=23)) | (".seh_save_preg", P(4..=15))
                ) {
                    self.diags.error(
                        reg_at,
                        if name.ends_with("zreg") {
                            "expected a register from z8 to z23"
                        } else {
                            "expected a register from p4 to p15"
                        },
                    );
                    return None;
                }
                SaveSve {
                    reg,
                    offset: self.arm64_unwind_offset(cur, name, 1, 0, 255)? as u8,
                }
            }
            ".seh_set_fp" => SetFp,
            ".seh_add_fp" => match self.arm64_unwind_offset(cur, name, 8, 0, 2040)? {
                0 => SetFp,
                n => AddFp((n / 8) as u8),
            },
            ".seh_nop" => Nop,
            ".seh_save_next" => SaveNext,
            ".seh_trap_frame" => Special(0xe8),
            ".seh_pushframe" => Special(0xe9),
            ".seh_context" => Special(0xea),
            ".seh_ec_context" => Special(0xeb),
            ".seh_clear_unwound_to_call" => Special(0xec),
            ".seh_pac_sign_lr" => PacSignLr,
            _ => {
                self.diags
                    .error(span, format!("`{name}` is not an ARM64 unwind directive"));
                return None;
            }
        })
    }
}

impl Op {
    /// The next save in an ascending run of register pairs. This is
    /// checked in prologue order, even when reading an epilogue.
    fn next_pair(self) -> Option<Op> {
        match self {
            Save {
                reg,
                pair: true,
                pre,
                offset,
            } => Some(Save {
                reg: match reg {
                    X(n) if n <= 27 => X(n + 2),
                    D(n) if n <= 12 => D(n + 2),
                    _ => return None,
                },
                pair: true,
                pre: false,
                offset: if pre { 16 } else { offset + 16 },
            }),
            SaveAny {
                reg,
                pair: true,
                pre,
                scaled,
            } => Some(SaveAny {
                reg: match reg {
                    X(n) if n <= 27 => X(n + 2),
                    D(n) if n <= 28 => D(n + 2),
                    Q(n) if n <= 28 => Q(n + 2),
                    _ => return None,
                },
                pair: true,
                pre: false,
                scaled: if pre { 1 } else { scaled + 1 },
            }),
            _ => None,
        }
    }

    /// LLVM folds adjacent integer saves to save_next. Explicit save_next
    /// works on floating-point pairs as well. Track the equivalent full
    /// operation when a run contains more than two pairs.
    pub(super) fn normalize(ops: &mut [Op]) -> bool {
        let mut next: Option<Op> = None;
        for op in ops {
            let actual = if *op == SaveNext {
                let Some(pair) = next else { return false };
                pair
            } else {
                *op
            };
            if Some(actual) == next && matches!(actual, Save { reg: X(_), .. }) {
                *op = SaveNext;
            }
            next = actual.next_pair();
        }
        true
    }

    /// Windows reads multi-byte opcodes most significant byte first,
    /// even though the header and scope words are little endian.
    pub(super) fn encode(self, out: &mut Vec<u8>) {
        let two = |out: &mut Vec<u8>, n: u16| out.extend_from_slice(&n.to_be_bytes());
        match self {
            Alloc(n) if n < 512 => out.push((n / 16) as u8),
            // LLVM switches to alloc_l at 16 KiB, even though alloc_m
            // has another bit of range in the Windows specification.
            Alloc(n) if n < 16384 => two(out, 0xc000 | (n / 16) as u16),
            Alloc(n) => out.extend_from_slice(&(0xe000_0000 | (n / 16)).to_be_bytes()),
            FpLr { pre: false, offset } => out.push(0x40 | (offset / 8) as u8),
            FpLr { pre: true, offset } => out.push(0x80 | ((offset / 8) - 1) as u8),
            Save {
                reg: X(19),
                pair: true,
                pre: true,
                offset,
            } if offset <= 248 => out.push(0x20 | (offset / 8) as u8),
            Save {
                reg,
                pair,
                pre,
                offset,
            } => {
                let (prefix, reg, shift) = match (reg, pair, pre) {
                    (X(n), true, false) => (0xc800, n - 19, 6),
                    (X(n), true, true) => (0xcc00, n - 19, 6),
                    (X(n), false, false) => (0xd000, n - 19, 6),
                    (X(n), false, true) => (0xd400, n - 19, 5),
                    (D(n), true, false) => (0xd800, n - 8, 6),
                    (D(n), true, true) => (0xda00, n - 8, 6),
                    (D(n), false, false) => (0xdc00, n - 8, 6),
                    (D(n), false, true) => (0xde00, n - 8, 5),
                    _ => unreachable!("validated integer or floating-point save"),
                };
                two(
                    out,
                    prefix | (u16::from(reg) << shift) | (offset / 8 - u16::from(pre)),
                );
            }
            LrPair { reg, offset } => two(
                out,
                0xd600 | (u16::from((reg - 19) / 2) << 6) | (offset / 8),
            ),
            SaveAny {
                reg,
                pair,
                pre,
                scaled,
            } => {
                let (bank, n) = match reg {
                    X(n) => (0, n),
                    D(n) => (1, n),
                    Q(n) => (2, n),
                    _ => unreachable!("validated save_any register"),
                };
                out.extend_from_slice(&[
                    0xe7,
                    (u8::from(pair) << 6) | (u8::from(pre) << 5) | n,
                    (bank << 6) | scaled,
                ]);
            }
            SaveSve { reg, offset } => {
                let n = match reg {
                    Z(n) => n - 8,
                    P(n) => 0x10 | n,
                    _ => unreachable!("validated SVE register"),
                };
                out.extend_from_slice(&[0xe7, ((offset >> 6) << 5) | n, 0xc0 | (offset & 63)]);
            }
            AllocZ(n) => out.extend_from_slice(&[0xdf, n]),
            SetFp => out.push(0xe1),
            AddFp(n) => out.extend_from_slice(&[0xe2, n]),
            Nop => out.push(0xe3),
            SaveNext => out.push(0xe6),
            Special(n) => out.push(n),
            PacSignLr => out.push(0xfc),
        }
    }
}
