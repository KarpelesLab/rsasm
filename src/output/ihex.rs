//! Intel HEX output: the flat image [`super::raw`] builds, as text records.
//!
//! The records are laid out as llvm-objcopy's Intel HEX writer lays out a
//! binary it is given, which is what `tools/xas-diff` checks them against, and
//! for an image without gaps they are also what the Macro Assembler AS's
//! `p2hex` writes: sixteen data bytes to a record from the image's first
//! address, a record never crossing a 64 KiB boundary, an extended segment
//! address record (type 02) for an address below 1 MiB that needs one and an
//! extended linear address record (type 04) above it, and an end-of-file
//! record. No start address is written.
//!
//! The gaps between the pieces of an image are written as the zeros `-f bin`
//! puts there, so the two formats load the same bytes. AS's `p2hex` and
//! sdld leave reserved space out instead.

use super::OutputError;
use crate::assembler::Assembler;

/// Data bytes per record.
const RECORD: usize = 16;

/// Builds the Intel HEX text of the flat image.
pub fn build(asm: &Assembler) -> Result<Vec<u8>, OutputError> {
    #[cfg(feature = "avr")]
    if asm.options.dialect == crate::lexer::Dialect::AvrAsm2 && !asm.options.relocatable {
        return avrasm(asm);
    }
    let image = super::raw::build_image(asm, Some(1 << 32))?;
    let start = super::raw::image_start(asm);
    encode(start, &image)
}

/// AVRASM2 uses separate address spaces. Keep unprogrammed ranges absent
/// and use the AVR ELF toolchain's EEPROM base so flash and EEPROM can
/// coexist in one Intel HEX file.
#[cfg(feature = "avr")]
fn avrasm(asm: &Assembler) -> Result<Vec<u8>, OutputError> {
    let mut out = Vec::new();
    let mut window = 0;
    for (name, base) in [(".text", 0), (".eeprom", 0x810000)] {
        let Some(section) = asm
            .sections
            .iter()
            .find(|s| asm.interner.get(s.name) == name)
        else {
            continue;
        };
        let start = section
            .origin
            .unwrap_or(0)
            .checked_add(base)
            .ok_or_else(|| OutputError::Unsupported("Intel HEX address overflow".into()))?;
        let image = asm.section_bytes(section.id);
        let mut at = 0usize;
        for frag in &section.frags {
            if matches!(
                frag.kind,
                crate::section::FragKind::Org { .. } | crate::section::FragKind::Fill { .. }
            ) {
                let next = frag.offset as usize;
                if next > at {
                    encode_range(&mut out, &mut window, start + at as u64, &image[at..next])?;
                }
                at = next + frag.size() as usize;
            }
        }
        if at < image.len() {
            encode_range(&mut out, &mut window, start + at as u64, &image[at..])?;
        }
    }
    record(&mut out, 0, 0x01, &[]);
    Ok(out)
}

/// The Intel HEX records for `image` loaded at `start`.
/// Not API.
#[doc(hidden)]
pub fn encode(start: u64, image: &[u8]) -> Result<Vec<u8>, OutputError> {
    let mut out = Vec::new();
    encode_range(&mut out, &mut 0, start, image)?;
    record(&mut out, 0, 0x01, &[]);
    Ok(out)
}

fn encode_range(
    out: &mut Vec<u8>,
    base: &mut u64,
    start: u64,
    image: &[u8],
) -> Result<(), OutputError> {
    let end = start
        .checked_add(image.len() as u64)
        .ok_or_else(|| OutputError::Unsupported("Intel HEX address overflow".into()))?;
    if end > 1 << 32 {
        return Err(OutputError::Unsupported(format!(
            "Intel HEX addresses 4 GiB; this image ends at {end:#x}"
        )));
    }
    // Each line needs 12 bytes besides its two digits per data byte.
    // Only the first 64 KiB boundary can split a 16-byte record. Count
    // the address records too, including a possible segment reset.
    let crossings = (end.saturating_sub(1) >> 16).saturating_sub(start >> 16);
    let records = image.len() as u64 / RECORD as u64 + 2;
    let bound = 2 * image.len() as u64 + 12 * (records + 1) + 16 * (crossings + 2);
    let too_large = || OutputError::Unsupported("Intel HEX output too large".into());
    out.try_reserve_exact(usize::try_from(bound).map_err(|_| too_large())?)
        .map_err(|_| too_large())?;
    // The base the extended address records have set, and whether the last
    // one was a segment record, which a linear one has to cancel.
    let mut segment = *base != 0 && *base < 1 << 20;
    let mut addr = start;
    let mut rest = image;
    while !rest.is_empty() {
        let window = addr & !0xffff;
        if window != *base {
            if addr < 1 << 20 {
                record(out, 0, 0x02, &[(window >> 12) as u8, 0]);
                segment = window != 0;
            } else {
                if segment {
                    record(out, 0, 0x02, &[0, 0]);
                    segment = false;
                }
                record(out, 0, 0x04, &[(window >> 24) as u8, (window >> 16) as u8]);
            }
            *base = window;
        }
        let room = (window + 0x10000 - addr) as usize;
        let n = rest.len().min(RECORD).min(room);
        record(out, (addr & 0xffff) as u16, 0x00, &rest[..n]);
        rest = &rest[n..];
        addr += n as u64;
    }
    Ok(())
}

/// Appends one record: `:`, the byte count, the 16-bit address, the type,
/// the data and the two's-complement checksum of all of those bytes.
fn record(out: &mut Vec<u8>, addr: u16, kind: u8, data: &[u8]) {
    let head = [data.len() as u8, (addr >> 8) as u8, addr as u8, kind];
    let mut sum = 0u8;
    out.push(b':');
    for &byte in head.iter().chain(data) {
        sum = sum.wrapping_add(byte);
        super::push_hex(out, byte);
    }
    super::push_hex(out, sum.wrapping_neg());
    out.push(b'\n');
}

#[cfg(test)]
mod tests {
    use super::encode;

    fn text(start: u64, image: &[u8]) -> String {
        String::from_utf8(encode(start, image).unwrap()).unwrap()
    }

    // The expected text in these was written by llvm-objcopy 22, `-I binary
    // -O ihex --change-section-address .data=<start>`, from the same bytes.

    #[test]
    fn records_run_sixteen_bytes_from_the_first_address() {
        let image: Vec<u8> = (1..=12).flat_map(|i| [0x74, i]).collect();
        assert_eq!(
            text(0x105, &image),
            ":100105007401740274037404740574067407740826\n\
             :080115007409740A740B740CE8\n\
             :00000001FF\n"
        );
    }

    #[test]
    fn an_address_past_64k_takes_a_segment_record() {
        assert_eq!(
            text(0x1fff8, &[0; 24]),
            ":020000021000EC\n\
             :08FFF800000000000000000001\n\
             :020000022000DC\n\
             :1000000000000000000000000000000000000000F0\n\
             :00000001FF\n"
        );
    }

    #[test]
    fn an_address_past_1m_takes_a_linear_record() {
        assert_eq!(
            text(0xffff8, &[0; 24]),
            ":02000002F0000C\n\
             :08FFF800000000000000000001\n\
             :020000020000FC\n\
             :020000040010EA\n\
             :1000000000000000000000000000000000000000F0\n\
             :00000001FF\n"
        );
        assert_eq!(
            text(0x12345678, &[0; 8]),
            ":020000041234B4\n\
             :0856780000000000000000002A\n\
             :00000001FF\n"
        );
    }

    #[test]
    fn an_empty_image_is_just_the_end_record() {
        assert_eq!(text(0, &[]), ":00000001FF\n");
    }
}
