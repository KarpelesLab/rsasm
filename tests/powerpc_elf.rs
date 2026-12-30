//! Relocations checked against powerpc64-linux-gnu-as 2.47 with -a32,
//! -a64 -mpower10, or -a64 -mpower10 -mlittle for powerpc64le.
#![cfg(feature = "powerpc")]

mod common;
use common::*;

fn relocations(arch: &str, src: &str) -> Vec<(u64, u32, i64)> {
    let asm = assemble_for(arch, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    asm.relocs
        .iter()
        .map(|r| (r.offset, r.kind, r.addend))
        .collect()
}

#[test]
fn small_data_and_negated_addresses() {
    // Only SDA21 also patches RA, so its offset points at the opcode.
    let src = "lwz 3,x@sda21+4(0)
               lwz 4,x@sdarel(13)
               lwz 5,x@sda2rel(2)
               lwz 6,x@sdai16(13)
               lwz 7,x@sda2i16(2)
               addi 8,0,x@sda21
               addi 9,2,x@relsda
               addi 10,2,x@naddr16
               addi 11,2,x@naddr@l
               lis 12,x@naddr@h
               lis 13,x@naddr@ha\n";
    let expected = vec![
        (0, 109, 4),
        (6, 32, 0),
        (10, 108, 0),
        (14, 106, 0),
        (18, 107, 0),
        (20, 109, 0),
        (26, 116, 0),
        (30, 102, 0),
        (34, 103, 0),
        (38, 104, 0),
        (42, 105, 0),
    ];
    assert_eq!(relocations("ppc603", src), expected);
    assert_eq!(relocations("e500", src), expected);
    assert_eq!(
        text_for("powerpc", "lwz 3,x@sda21(13)\n"),
        [0x80, 0x6d, 0, 0]
    );
}

#[test]
fn section_and_plt_fields_respect_byte_order_and_opcode_bits() {
    let src = "addi 3,4,x@sectoff
               addi 3,4,x@sectoff@l
               lis 3,x@sectoff@h
               lis 3,x@sectoff@ha
               addi 3,4,x@plt@l
               lis 3,x@plt@h
               lis 3,x@plt@ha\n";
    for (arch, delta) in [("powerpc", 2), ("powerpc64", 2), ("powerpc64le", 0)] {
        let kinds = [33, 34, 35, 36, 29, 30, 31];
        let expected = kinds
            .into_iter()
            .enumerate()
            .map(|(i, k)| (4 * i as u64 + delta, k, 0))
            .collect::<Vec<_>>();
        assert_eq!(relocations(arch, src), expected);
    }
    let ds = "ld 3,x@sectoff(4)\nld 3,x@sectoff@l(4)\nld 3,x@plt@l(4)\n";
    assert_eq!(
        relocations("powerpc64", ds),
        [(2, 61, 0), (6, 62, 0), (10, 60, 0)]
    );
    assert_eq!(
        relocations("powerpc64le", ds),
        [(0, 61, 0), (4, 62, 0), (8, 60, 0)]
    );
}

#[test]
fn power10_no_toc_calls_and_prefixed_tls_references() {
    let src = "bl __tls_get_addr@notoc(x@tlsgd)
               b target@notoc
               pld 3,x@got@dtprel@pcrel(0),1\n";
    for arch in ["powerpc64", "powerpc64le"] {
        assert_eq!(
            relocations(arch, src),
            [(0, 107, 0), (0, 116, 0), (4, 116, 0), (8, 151, 0)]
        );
    }
    // GNU as chooses REL24_P9NOTOC for targets without POWER10 instructions.
    assert_eq!(relocations("ppc620", "bl target@notoc\n"), [(0, 124, 0)]);
}

#[test]
fn invalid_abi_or_field_does_not_drop_the_modifier() {
    for (arch, src, needle) in [
        ("powerpc64", "lwz 3,x@sda21(0)", "32-bit PowerPC object"),
        ("powerpc64le", "addi 3,4,x@sdarel", "32-bit PowerPC object"),
        ("powerpc", "lwz 3,8@sda21(0)", "needs a symbol"),
        ("powerpc", "addi 3,4,9@sectoff", "needs a symbol"),
        ("powerpc64", "ld 3,x@sectoff@ha(4)", "DS-form"),
        ("powerpc64", "ld 3,x@plt@h(4)", "DS-form"),
        ("powerpc", "bl target@notoc", "64-bit object"),
        ("powerpc64", "ba target@notoc", "24-bit PC-relative"),
        ("powerpc64", "beq target@notoc", "24-bit PC-relative"),
    ] {
        let err = errors_for(arch, &format!("{src}\n"));
        assert!(err.contains(needle), "{arch} {src}: {err}");
    }
    for src in [
        "x: lwz 3,x@sda21(0)",
        "x: addi 3,4,x@sectoff",
        "x: lis 3,x@plt@ha",
    ] {
        let asm = assemble_flat_for("powerpc", &format!("{src}\n"), 0);
        assert!(asm.diags.has_errors(), "{src}");
    }
}
