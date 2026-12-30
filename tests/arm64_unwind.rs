//! Decode the Windows ARM64 runtime function and exception records directly.
//! tools/coff-diff also compares these sources with LLVM's complete objects.

#![cfg(feature = "aarch64")]

use rsasm::arch;
use rsasm::assembler::{Assembler, Options};
use rsasm::output::{self, Format};

fn assemble(src: &str) -> Result<Vec<u8>, String> {
    let mut asm = Assembler::new(
        arch::lookup("aarch64").unwrap(),
        Options::new().with_format(Format::Coff),
    );
    asm.assemble_str("in.s", src);
    if !asm.finish() || asm.diags.has_errors() {
        return Err(asm.diags.render(&asm.sm, false));
    }
    output::coff::build(&asm).map_err(|e| e.to_string())
}

fn case(prefix: &str) -> Vec<u8> {
    let source = include_str!("../tools/coff-diff/aarch64-unwind.txt")
        .split("=== ARM64 ")
        .find(|s| s.starts_with(prefix))
        .unwrap()
        .split_once('\n')
        .unwrap()
        .1;
    assemble(source).unwrap()
}

fn half(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn section<'a>(obj: &'a [u8], name: &str) -> (&'a [u8], Vec<u32>) {
    let hdr = obj[20..]
        .as_chunks::<40>()
        .0
        .iter()
        .take(half(obj, 2) as usize)
        .find(|s| s.starts_with(name.as_bytes()))
        .unwrap();
    let data = word(hdr, 20) as usize;
    let relocs = word(hdr, 24) as usize;
    let offsets = (0..half(hdr, 32) as usize)
        .map(|i| {
            let at = relocs + 10 * i;
            assert_eq!(half(obj, at + 8), 2, "IMAGE_REL_ARM64_ADDR32NB");
            word(obj, at)
        })
        .collect();
    (&obj[data..data + word(hdr, 16) as usize], offsets)
}

#[test]
fn packed_frames_describe_saved_registers_and_return_address() {
    for (name, length, reg_i, reg_f, cr, bytes) in [
        ("chained packed", 36, 2, 1, 3, 80),
        ("PAC signed", 44, 4, 0, 2, 48),
    ] {
        let b = case(name);
        let (pdata, relocs) = section(&b, ".pdata");
        assert_eq!(relocs, [0]);
        assert!(section(&b, ".xdata").0.is_empty());
        assert_eq!(pdata.len(), 8);
        let w = word(pdata, 4);
        assert_eq!(w & 3, 1);
        assert_eq!(w & 0x1ffc, length);
        assert_eq!((w >> 13) & 7, reg_f);
        assert_eq!((w >> 16) & 15, reg_i);
        assert_eq!((w >> 20) & 1, 0);
        assert_eq!((w >> 21) & 3, cr);
        assert_eq!((w >> 23) * 16, bytes);
    }
}

#[test]
fn full_records_keep_handler_data_and_share_epilogue_suffixes() {
    let b = case("exception handler");
    let (pdata, prelocs) = section(&b, ".pdata");
    assert_eq!(prelocs, [0, 4, 8, 12]);
    assert_eq!(word(pdata, 8), 24);
    assert_eq!(word(pdata, 12), 16);
    let (xdata, xrelocs) = section(&b, ".xdata");
    assert_eq!(xrelocs, [8]);
    // X and E set. A single two-instruction epilogue reads the prologue.
    assert_eq!(word(xdata, 0), 0x0830_0006);
    assert_eq!(&xdata[4..8], &[0xd2, 0xc2, 2, 0xe4]);
    assert_eq!(word(xdata, 12), 0);
    // Two scopes point one byte past set_fp in the same sequence.
    assert_eq!(word(xdata, 16), 0x0880_0007);
    assert_eq!(word(xdata, 20), (1 << 22) | 3);
    assert_eq!(word(xdata, 24), (1 << 22) | 5);
    assert_eq!(&xdata[28..], &[0xe1, 0x81, 0xe4, 0xe3]);
}

#[test]
fn unwind_opcodes_are_big_endian_and_epilogues_can_differ() {
    let b = case("epilogue has");
    let (codes, _) = section(&b, ".xdata");
    assert_eq!(word(codes, 0), 0x1120_0006);
    assert_eq!(&codes[4..], &[0xe1, 0x40, 2, 0xe4, 0x83, 0xe4, 0xe3, 0xe3]);

    let b = case("Windows 11");
    let (codes, _) = section(&b, ".xdata");
    assert_eq!(
        &codes[4..],
        &[
            0xe3, 0xe7, 0x7f, 0xe0, 0xe7, 0x6f, 0xff, 0xdf, 8, 0xe7, 0x60, 0x40, 0xe7, 0x10, 0x81,
            0xe0, 0, 4, 0, 0xe4
        ]
    );
    let b = case("large allocation");
    let (codes, _) = section(&b, ".xdata");
    assert_eq!(&codes[4..], &[0xe2, 4, 0x44, 0xc0, 0x20, 0xe4, 0xe3, 0xe3]);
}

#[test]
fn extended_counts_and_long_functions_use_more_than_one_header_word() {
    let mut src = String::from(".text\nf:\n.seh_proc f\n");
    src.push_str(&"nop\n.seh_nop\n".repeat(124));
    src.push_str(".seh_endprologue\n");
    src.push_str(&".seh_startepilogue\n.seh_endepilogue\nret\n".repeat(32));
    src.push_str(".seh_endproc\n");
    let b = assemble(&src).unwrap();
    let (info, _) = section(&b, ".xdata");
    assert_eq!(word(info, 0), 156);
    assert_eq!(word(info, 4), 32 | (32 << 16));
    for i in 0..32 {
        assert_eq!(word(info, 8 + 4 * i), (124 + i as u32) | (124 << 22));
    }
    let b = assemble(concat!(
        ".seh_proc f\nf: sub sp,sp,#16\n.seh_stackalloc 16\n.seh_endprologue\n",
        ".space 1048564\n.seh_startepilogue\nadd sp,sp,#16\n.seh_stackalloc 16\n",
        ".seh_endepilogue\nret\n.seh_endproc\n",
    ))
    .unwrap();
    let (table, rels) = section(&b, ".pdata");
    assert_eq!(rels, [0, 4, 8, 12]);
    // The split must leave both instructions of the epilogue together.
    assert_eq!(word(table, 8), 0xffff8);
    assert_eq!(word(table, 12), 8);
    let (info, _) = section(&b, ".xdata");
    assert_eq!(word(info, 0), 0x0803_fffe);
    assert_eq!(word(info, 8), 0x0860_0002);
    assert_eq!(&info[12..], &[0xe5, 1, 0xe4, 0xe3]);
}

#[test]
fn malformed_records_are_rejected_before_any_fields_can_wrap() {
    for directive in [
        ".seh_save_reg x18,0",
        ".seh_save_regp x30,0",
        ".seh_save_lrpair x20,0",
        ".seh_save_reg_x x19,0",
        ".seh_save_fregp d15,16",
        ".seh_save_freg_x d8,264",
        ".seh_save_fplr 506",
        ".seh_save_fplr_x 520",
        ".seh_save_r19r20_x 256",
        ".seh_stackalloc 8",
        ".seh_stackalloc 268435456",
        ".seh_add_fp 2048",
        ".seh_save_any_reg_px q31,16",
        ".seh_save_any_reg_p d2,8",
        ".seh_save_zreg z24,7",
        ".seh_save_preg p3,5",
        ".seh_allocz 256",
        ".seh_save_next",
    ] {
        let src =
            format!(".seh_proc f\nf: nop\n{directive}\n.seh_endprologue\nret\n.seh_endproc\n");
        assert!(assemble(&src).is_err(), "{directive}");
    }
    for (src, msg) in [
        ("nop\n.seh_endprologue\n", "prologue contains 1 instruction"),
        (
            ".seh_endprologue\n.seh_startepilogue\nnop\n.seh_endepilogue\n",
            "epilogue contains 1 instruction",
        ),
        (".seh_endprologue\n.seh_startepilogue\n", "unterminated"),
        (".seh_endprologue\n.seh_endepilogue\n", "without"),
        (".seh_endprologue\n.seh_endprologue\n", "duplicate"),
        (".seh_endprologue\n.byte 1\n", "aligned"),
        (".seh_endprologue\n.seh_handler h\n", "@except"),
        ("nop\n.seh_nop\n", "no `.seh_endprologue`"),
    ] {
        let err = assemble(&format!(".seh_proc f\nf:\n{src}ret\n.seh_endproc\n")).unwrap_err();
        assert!(err.contains(msg), "{err}");
    }
    let excessive = format!(
        ".seh_proc f\nf:\n{}.seh_endprologue\nret\n.seh_endproc\n",
        "nop\n.seh_nop\n".repeat(1020)
    );
    assert!(assemble(&excessive).unwrap_err().contains("255 words"));
}
