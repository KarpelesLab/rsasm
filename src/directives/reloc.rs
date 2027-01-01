//! GNU .reloc creates an ELF relocation record without changing any bytes.
//! An absolute offset is section-relative. A label can select a different
//! section, including one that has not been seen yet.

use crate::assembler::{Assembler, Relocation};
use crate::cursor::Cursor;
use crate::expr::{ExprRef, Value};
use crate::lexer::Punct;
use crate::output::{Format, elf};
use crate::reloc::{RelocClass, RelocDesc};
use crate::section::SectionId;
use crate::source::Span;
use crate::symbol::Binding;

pub(crate) struct Explicit {
    /// The absolute section has no default relocation destination.
    section: Option<SectionId>,
    offset: ExprRef,
    target: Option<ExprRef>,
    kind: u32,
    size: u8,
    pcrel: bool,
    span: Span,
}

// Spellings and numbers from the processor ABIs. Each entry is its
// position in the table plus the indicated base. A dash is a gap.
fn number(name: &str, base: u32, table: &str) -> Option<u32> {
    table
        .split_ascii_whitespace()
        .position(|s| s == name && s != "-")
        .map(|i| base + i as u32)
}

fn x86_64(name: &str) -> Option<(u32, u8, bool)> {
    let kind = number(name, 0, "
        NONE 64 PC32 GOT32 PLT32 COPY GLOB_DAT JUMP_SLOT RELATIVE GOTPCREL
        32 32S 16 PC16 8 PC8 DTPMOD64 DTPOFF64 TPOFF64 TLSGD
        TLSLD DTPOFF32 GOTTPOFF TPOFF32 PC64 GOTOFF64 GOTPC32 GOT64 GOTPCREL64 GOTPC64
        GOTPLT64 PLTOFF64 SIZE32 SIZE64 GOTPC32_TLSDESC TLSDESC_CALL TLSDESC IRELATIVE RELATIVE64 PC32_BND
        PLT32_BND GOTPCRELX REX_GOTPCRELX CODE_4_GOTPCRELX CODE_4_GOTTPOFF CODE_4_GOTPC32_TLSDESC
        CODE_5_GOTPCRELX CODE_5_GOTTPOFF CODE_5_GOTPC32_TLSDESC CODE_6_GOTPCRELX CODE_6_GOTTPOFF CODE_6_GOTPC32_TLSDESC
    ").or_else(|| number(name, 250, "GNU_VTINHERIT GNU_VTENTRY"))?;
    let width = match kind {
        0 | 5 | 35 | 250 | 251 => 0,
        1 | 6..=8 | 16..=18 | 24 | 25 | 27..=31 | 33 | 37 | 38 => 8,
        12 | 13 => 2,
        14 | 15 => 1,
        36 => 16,
        _ => 4,
    };
    Some((
        kind,
        width,
        matches!(
            kind,
            2 | 4 | 9 | 13 | 15 | 19 | 20 | 22 | 24 | 26 | 28 | 29 | 34 | 39..=51
        ),
    ))
}

fn i386(name: &str) -> Option<(u32, u8, bool)> {
    let kind = number(name, 0, "
        NONE 32 PC32 GOT32 PLT32 COPY GLOB_DAT JUMP_SLOT RELATIVE GOTOFF
        GOTPC 32PLT - - TLS_TPOFF TLS_IE TLS_GOTIE TLS_LE TLS_GD TLS_LDM
        16 PC16 8 PC8 TLS_GD_32 TLS_GD_PUSH TLS_GD_CALL TLS_GD_POP TLS_LDM_32 TLS_LDM_PUSH
        TLS_LDM_CALL TLS_LDM_POP TLS_LDO_32 TLS_IE_32 TLS_LE_32 TLS_DTPMOD32 TLS_DTPOFF32 TLS_TPOFF32 SIZE32 TLS_GOTDESC
        TLS_DESC_CALL TLS_DESC IRELATIVE GOT32X
    ").or_else(|| number(name, 250, "GNU_VTINHERIT GNU_VTENTRY"))?;
    let width = match kind {
        0 | 5 | 25..=27 | 29..=31 | 40 | 250 | 251 => 0,
        20 | 21 => 2,
        22 | 23 => 1,
        41 => 8,
        _ => 4,
    };
    Some((kind, width, matches!(kind, 2 | 4 | 10 | 21 | 23)))
}

fn mips(name: &str, elf64: bool, rela: bool) -> Option<(u32, u8, bool)> {
    // MIPS ELF psABI. An instruction field such as HI16 still requires
    // the whole four-byte instruction, including a JALR linker hint.
    let kind = number(
        name,
        0,
        "
        NONE 16 32 REL32 26 HI16 LO16 GPREL16 LITERAL GOT16
        PC16 CALL16 GPREL32 - - - SHIFT5 SHIFT6 64 GOT_DISP
        GOT_PAGE GOT_OFST GOT_HI16 GOT_LO16 SUB INSERT_A INSERT_B DELETE HIGHER HIGHEST
        CALL_HI16 CALL_LO16 SCN_DISP REL16 - - RELGOT JALR TLS_DTPMOD32 TLS_DTPREL32
        TLS_DTPMOD64 TLS_DTPREL64 TLS_GD TLS_LDM TLS_DTPREL_HI16 TLS_DTPREL_LO16 TLS_GOTTPREL
        TLS_TPREL32 TLS_TPREL64 TLS_TPREL_HI16 TLS_TPREL_LO16
    ",
    )
    .or_else(|| number(name, 60, "PC21_S2 PC26_S2 PC18_S3 PC19_S2 PCHI16 PCLO16"))
    .or_else(|| number(name, 248, "PC32 EH GNU_REL16_S2"))?;
    let width = match kind {
        25..=27 | 33 | 36 if !rela => return None,
        38 | 39 | 47 if elf64 => return None,
        40 | 41 | 48 if !elf64 => return None,
        0 => 0,
        33 => 2,
        18 | 24 | 40 | 41 | 48 => 8,
        _ => 4,
    };
    Some((kind, width, matches!(kind, 10 | 60..=65 | 248 | 250)))
}

fn riscv(name: &str) -> Option<(u32, u8, bool)> {
    // RISC-V ELF psABI, static instruction and data relocations.
    let kind = number(name, 0, "NONE 32 64")
        .or_else(|| number(name, 16, "
            BRANCH JAL CALL CALL_PLT GOT_HI20 TLS_GOT_HI20 TLS_GD_HI20 PCREL_HI20 PCREL_LO12_I PCREL_LO12_S
            HI20 LO12_I LO12_S TPREL_HI20 TPREL_LO12_I TPREL_LO12_S TPREL_ADD
            ADD8 ADD16 ADD32 ADD64 SUB8 SUB16 SUB32 SUB64 GOT32_PCREL - ALIGN RVC_BRANCH RVC_JUMP
            RVC_LUI GPREL_I GPREL_S TPREL_I TPREL_S RELAX SUB6 SET6 SET8 SET16 SET32 32_PCREL - PLT32 SET_ULEB128 SUB_ULEB128
            TLSDESC_HI20 TLSDESC_LOAD_LO12 TLSDESC_ADD_LO12 TLSDESC_CALL
        "))?;
    let width = match kind {
        0 | 43 | 51 => 0,
        2 | 18 | 19 | 36 | 40 => 8,
        33 | 37 | 52..=54 | 60 | 61 => 1,
        34 | 38 | 44..=46 | 55 => 2,
        _ => 4,
    };
    Some((
        kind,
        width,
        matches!(kind, 16..=25 | 41 | 44 | 45 | 57 | 59 | 62),
    ))
}

fn aarch64(name: &str) -> Option<(u32, u8, bool)> {
    // AAELF64, static relocations.
    let kind = match name {
        "NONE" => 0,
        _ => number(name, 257, "
            ABS64 ABS32 ABS16 PREL64 PREL32 PREL16
            MOVW_UABS_G0 MOVW_UABS_G0_NC MOVW_UABS_G1 MOVW_UABS_G1_NC MOVW_UABS_G2 MOVW_UABS_G2_NC MOVW_UABS_G3
            MOVW_SABS_G0 MOVW_SABS_G1 MOVW_SABS_G2 LD_PREL_LO19 ADR_PREL_LO21 ADR_PREL_PG_HI21 ADR_PREL_PG_HI21_NC
            ADD_ABS_LO12_NC LDST8_ABS_LO12_NC TSTBR14 CONDBR19 - JUMP26 CALL26
            LDST16_ABS_LO12_NC LDST32_ABS_LO12_NC LDST64_ABS_LO12_NC
            MOVW_PREL_G0 MOVW_PREL_G0_NC MOVW_PREL_G1 MOVW_PREL_G1_NC MOVW_PREL_G2 MOVW_PREL_G2_NC MOVW_PREL_G3
        ").or_else(|| number(name, 299, "
            LDST128_ABS_LO12_NC MOVW_GOTOFF_G0 MOVW_GOTOFF_G0_NC MOVW_GOTOFF_G1 MOVW_GOTOFF_G1_NC
            MOVW_GOTOFF_G2 MOVW_GOTOFF_G2_NC MOVW_GOTOFF_G3 GOTREL64 GOTREL32 GOT_LD_PREL19
            LD64_GOTOFF_LO15 ADR_GOT_PAGE LD64_GOT_LO12_NC LD64_GOTPAGE_LO15
        "))?,
    };
    let width = match kind {
        0 => 0,
        257 | 260 | 307 => 8,
        259 | 262 => 2,
        _ => 4,
    };
    Some((
        kind,
        width,
        matches!(kind, 260..=262 | 273..=276 | 279..=283 | 287..=293 | 309 | 311),
    ))
}

impl Assembler {
    fn explicit_kind(&self, name: &str) -> Option<(u32, u8, bool)> {
        if let Some(suffix) = name.strip_prefix("BFD_RELOC_") {
            let width = match suffix {
                "NONE" => return Some((0, 0, false)),
                "8" => 1,
                "16" => 2,
                "32" => 4,
                "64" => 8,
                _ => return None,
            };
            return self
                .target()
                .data_reloc(width, false)
                .map(|k| (k, width, false));
        }
        match self.target().elf_machine() {
            62 => x86_64(name.strip_prefix("R_X86_64_")?),
            3 => i386(name.strip_prefix("R_386_")?),
            8 => mips(
                name.strip_prefix("R_MIPS_")?,
                elf::is_elf64(self.target()),
                elf::target_uses_rela(self.target()),
            ),
            243 => riscv(name.strip_prefix("R_RISCV_")?),
            183 if elf::is_elf64(self.target()) => aarch64(name.strip_prefix("R_AARCH64_")?),
            _ => None,
        }
    }

    pub(super) fn dir_reloc(&mut self, cur: &mut Cursor<'_>, span: Span) {
        if self.options.format != Format::Elf || !self.options.relocatable {
            self.diags
                .error(span, "`.reloc` requires relocatable ELF output");
            cur.set_pos(cur.all().len());
            return;
        }
        let Some(offset) = self.parse_expr(cur) else {
            return;
        };
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags
                .error(span, "expected a comma before relocation type");
            return;
        }
        let Some((name, at)) = self.expect_name(cur) else {
            return;
        };
        let name = self.interner.get(name).to_ascii_uppercase();
        let Some((kind, size, pcrel)) = self.explicit_kind(&name) else {
            self.diags.error(
                at,
                format!(
                    "unknown relocation type `{name}` for {}",
                    self.target().name()
                ),
            );
            cur.set_pos(cur.all().len());
            return;
        };
        let target = if cur.eat_punct(Punct::Comma).is_some() {
            let Some(target) = self.parse_expr(cur) else {
                return;
            };
            Some(target)
        } else {
            None
        };
        self.explicit_relocs.push(Explicit {
            section: (!self.in_absolute).then_some(self.cur),
            offset,
            target,
            kind,
            size,
            pcrel,
            span,
        });
    }

    fn reloc_expression(&mut self, expr: ExprRef) -> Option<Value> {
        let at = self.exprs.span(expr);
        if self.find_modifier(expr).is_none() {
            match self.eval(expr) {
                Ok(value) if value.minus.is_none() => return Some(value),
                _ => {
                    if let Some(n) = self.placement_free_value(expr) {
                        return Some(Value::abs(n));
                    }
                }
            }
        }
        self.diags.error(
            at,
            "relocation requires a symbol plus addend or an absolute expression",
        );
        None
    }

    fn explicit_relocation(&mut self, r: Explicit) -> Option<Relocation> {
        let place = self.reloc_expression(r.offset)?;
        let (section, base) = if let Some(label) = place.plus {
            let Some(pos) = self.symbol_target_section(label) else {
                self.diags
                    .error(r.span, "relocation offset must name a defined section");
                return None;
            };
            pos
        } else if let Some(section) = r.section {
            (section, 0)
        } else {
            self.diags.error(
                r.span,
                "relocation offset in the absolute section must name an output section",
            );
            return None;
        };
        let length = self.section(section).size;
        let Some(offset) = base
            .checked_add_signed(place.addend)
            .filter(|&o| o <= length && u64::from(r.size) <= length - o)
        else {
            self.diags.error(r.span, "relocation field outside section");
            return None;
        };
        let mut value = match r.target {
            Some(e) => self.reloc_expression(e)?,
            None => Value::abs(0),
        };
        let rela = elf::target_uses_rela(self.target());
        // Only ordinary address fields permit replacing a temporary label
        // by its section and offset. A SIZE, GOT or paired relocation may
        // need the identity of the label itself.
        if rela
            && r.size != 0
            && self.target().data_reloc(r.size, r.pcrel) == Some(r.kind)
            && let Some(id) = value.plus
        {
            let sym = self.symbols.get(id);
            let name = self.interner.get(sym.name);
            if sym.binding == Binding::Local
                && (name.starts_with(".L") || name.contains('\0'))
                && let Some((section, at)) = self.symbol_target_section(id)
            {
                value.plus = Some(self.section_symbol(section));
                value.addend = value.addend.wrapping_add(at as i64);
            }
        }
        if !rela && value.addend != 0 {
            self.diags.error(
                r.span,
                "`.reloc` on ELF REL targets requires the addend in the section data",
            );
            return None;
        }
        #[cfg(feature = "x86")]
        if self.target().name() == "x32"
            && let Err(message) = crate::arch::x86::reloc::check_x32(r.kind, r.size, value.addend)
        {
            self.diags.error(r.span, message);
            return None;
        }
        if rela && !elf::is_elf64(self.target()) && i32::try_from(value.addend).is_err() {
            self.diags
                .error(r.span, "addend does not fit in an ELF32 relocation");
            return None;
        }
        self.section_mut(section).explicit = true;
        Some(Relocation {
            section,
            offset,
            symbol: value.plus,
            addend: value.addend,
            kind: r.kind,
            desc: RelocDesc {
                class: RelocClass::Plain,
                size: r.size,
                pcrel: r.pcrel,
                trailing: 0,
                subtrahend: None,
            },
        })
    }

    pub(crate) fn apply_explicit_relocs(&mut self) {
        for r in std::mem::take(&mut self.explicit_relocs) {
            if let Some(relocation) = self.explicit_relocation(r) {
                self.relocs.push(relocation);
            }
        }
    }
}
