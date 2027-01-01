//! Check linked images against their ABI fields. Use stdout so each test
//! also exercises in-memory linking without a host-specific loader.

use super::pipe;

fn linked(flags: &[&str], source: &str) -> Vec<u8> {
    let mut args = flags.to_vec();
    args.extend(["--link", "-o", "-", "-"]);
    let out = pipe(&args, source.as_bytes());
    assert!(
        out.status.success(),
        "{flags:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[test]
fn elf_entry_relocates_a_pointer_across_load_segments() {
    // (architecture, e_machine, ELF class in bytes, big endian)
    for (arch, machine, width, big) in [
        ("i386", 3, 4, false),
        ("x32", 62, 4, false),
        ("x86-64", 62, 8, false),
        #[cfg(feature = "arm")]
        ("arm", 40, 4, false),
        #[cfg(feature = "aarch64")]
        ("aarch64", 183, 8, false),
        #[cfg(feature = "riscv")]
        ("riscv32", 243, 4, false),
        #[cfg(feature = "riscv")]
        ("riscv64", 243, 8, false),
        #[cfg(feature = "powerpc")]
        ("powerpc64", 21, 8, true),
        #[cfg(feature = "powerpc")]
        ("powerpc64le", 21, 8, false),
        #[cfg(feature = "m68k")]
        ("m68k", 4, 4, true),
    ] {
        let unit = if width == 4 { "long" } else { "quad" };
        let source = format!(
            ".text\n.globl _start\n_start: .{unit} datum\n.data\ndatum: .long 0x12345678\n"
        );
        let image = linked(&["-a", arch, "-d", "gas"], &source);
        assert_eq!(&image[..4], b"\x7fELF", "{arch}");
        assert_eq!(image[4], (width / 4) as u8, "{arch}");
        assert_eq!(image[5], if big { 2 } else { 1 }, "{arch}");
        let read = |at: usize, n: usize| {
            let mut value = 0u64;
            for i in 0..n {
                value = (value << 8) | u64::from(image[at + if big { i } else { n - 1 - i }]);
            }
            value
        };
        assert_eq!(read(16, 2), 2, "{arch} ET_EXEC");
        assert_eq!(read(18, 2), machine, "{arch}");
        let entry = read(24, width);
        let phoff = read(24 + width, width) as usize;
        let size_at = if width == 4 { 42 } else { 54 };
        let phsize = read(size_at, 2) as usize;
        let count = read(size_at + 2, 2) as usize;
        // ELF64 moves p_flags before p_offset. In both classes p_offset,
        // p_vaddr, p_paddr and p_filesz are consecutive address-sized fields.
        let mapped = |addr: u64| {
            for i in 0..count {
                let ph = phoff + i * phsize;
                if read(ph, 4) == 1
                    && let Some(delta) = addr.checked_sub(read(ph + 2 * width, width))
                    && delta < read(ph + 4 * width, width)
                {
                    return (read(ph + width, width) + delta) as usize;
                }
            }
            panic!("{arch} has no PT_LOAD for {addr:#x}");
        };
        let datum = read(mapped(entry), width);
        assert_eq!(read(mapped(datum), 4), 0x12345678, "{arch}");
    }
}

#[cfg(feature = "arm")]
#[test]
fn thumb_function_sets_the_entry_state_bit() {
    let image = linked(
        &["-a", "thumb"],
        ".globl _start\n.thumb_func\n_start: bx lr\n",
    );
    assert_eq!(image[24] & 1, 1);
}

fn le32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[test]
fn win32_selects_i386_pe32_with_an_entry_rva() {
    let image = linked(
        &["-f", "win32", "-e", "entry"],
        ".globl entry\nentry: ret\n",
    );
    assert_eq!(&image[..2], b"MZ");
    let pe = le32(&image, 0x3c) as usize;
    assert_eq!(&image[pe..pe + 4], b"PE\0\0");
    assert_eq!(&image[pe + 4..pe + 6], &0x14cu16.to_le_bytes());
    let optional = pe + 24;
    assert_eq!(&image[optional..optional + 2], &0x10bu16.to_le_bytes());
    assert_ne!(le32(&image, optional + 16), 0);
}

#[test]
fn mach_o_file_type_entry_and_deployment_version() {
    for (target, cpu, ret) in [
        ("x86_64-apple-macos13.1", 0x0100_0007, &[0xc3][..]),
        #[cfg(feature = "aarch64")]
        (
            "arm64-apple-macos13.1",
            0x0100_000c,
            &[0xc0, 3, 0x5f, 0xd6][..],
        ),
    ] {
        for (mode, kind) in [("", 2), ("-pie", 2), ("-shared", 6), ("-bundle", 8)] {
            let mut args = vec!["-a", target];
            if !mode.is_empty() {
                args.push(mode);
            }
            let image = linked(&args, ".text\n.globl _main\n_main: ret\n");
            assert_eq!(le32(&image, 0), 0xfeed_facf);
            assert_eq!(le32(&image, 4), cpu);
            assert_eq!(le32(&image, 12), kind);
            let mut at = 32;
            let mut entry = None;
            let mut minos = None;
            let mut dylib = false;
            for _ in 0..le32(&image, 16) {
                match le32(&image, at) {
                    0x8000_0028 => {
                        entry = Some(u64::from_le_bytes(
                            image[at + 8..at + 16].try_into().unwrap(),
                        ))
                    }
                    0x32 => minos = Some(le32(&image, at + 12)),
                    0xd => dylib = true,
                    _ => {}
                }
                at += le32(&image, at + 4) as usize;
            }
            assert_eq!(minos, Some(0x000d_0100), "LC_BUILD_VERSION");
            assert_eq!(dylib, kind == 6, "LC_ID_DYLIB");
            assert_eq!(entry.is_some(), kind == 2, "LC_MAIN");
            if let Some(offset) = entry {
                assert_ne!(le32(&image, 24) & 0x20_0000, 0, "MH_PIE");
                assert!(image[offset as usize..].starts_with(ret));
            }
        }
    }
}

#[test]
fn invalid_link_modes_fail_before_assembly() {
    for flags in [
        &["-a", "i386", "-f", "macho"][..],
        &["-a", "i8086"],
        &["-a", "x86-64", "-bundle"],
        &["-a", "x86-64", "-f", "macho", "-shared", "-bundle"],
        &["-f", "win32", "--dynamic-linker", "ld.so"],
    ] {
        let mut args = flags.to_vec();
        args.extend(["--link", "-o", "-", "-"]);
        let out = pipe(&args, b".error \"assembled anyway\"\n");
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("assembled anyway"));
    }
}

#[test]
fn linked_firmware_preserves_addresses_gaps_and_entry_records() {
    const SOURCE: &str = ".globl reset\nreset: .long payload\n.data\npayload: .long 0x12345678\n";
    let image = linked(
        &["-a", "i386", "-f", "bin", "-T", "tests/cli/rom.ld"],
        SOURCE,
    );
    // A flat file starts at its lowest load address. The relocation still
    // contains the absolute address and the 12 unused bytes are zero.
    assert_eq!(image.len(), 20);
    assert_eq!(le32(&image, 0), 0x8010);
    assert_eq!(&image[4..16], &[0; 12]);
    assert_eq!(le32(&image, 16), 0x12345678);

    // Intel HEX has a two's-complement checksum. Type 03 carries CS:IP
    // and type 01 ends the image. --hex must not re-encode these records.
    let ihex = linked(
        &[
            "--32",
            "--oformat=ihex",
            "--script=tests/cli/rom.ld",
            "--hex",
        ],
        SOURCE,
    );
    assert_eq!(
        std::str::from_utf8(&ihex)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        [
            ":0480000010800000EC",
            ":048010007856341258",
            ":040000030000800079",
            ":00000001FF"
        ],
    );

    // Motorola S1 records have a two-byte address, a count including the
    // checksum and a one's-complement checksum. S9 carries the entry.
    let srec = linked(
        &["--32", "-f", "srec", "-Ttests/cli/rom.ld", "--hex"],
        SOURCE,
    );
    let mut records = std::str::from_utf8(&srec).unwrap().lines();
    assert!(records.next().unwrap().starts_with("S0"));
    assert_eq!(
        records.collect::<Vec<_>>(),
        ["S107800010800000E8", "S10780107856341254", "S90380007C"]
    );
}

#[test]
fn section_gc_keeps_referenced_data_and_drops_only_unused_sections() {
    let source = ".globl _start\n_start: .long payload\n.data\npayload: .long 0x12345678\n.section .data.unused,\"aw\"\n.long 0xdeadbeef\n";
    let mut args = vec!["--32", "--oformat", "binary"];
    let all = linked(&args, source);
    assert!(all.ends_with(&0xdeadbeefu32.to_le_bytes()));
    args.push("--gc-sections");
    let live = linked(&args, source);
    assert!(live.ends_with(&0x12345678u32.to_le_bytes()));
    assert_eq!(live.len() + 4, all.len());
}

#[cfg(feature = "m68k")]
#[test]
fn amiga_load_file_has_code_and_a_data_relocation() {
    let source = ".text\n.globl _start\n_start: moveq #0,%d0\n rts\n.long hello\n.data\nhello: .long 0x12345678\n";
    let image = linked(&["-d", "gas", "-f", "hunk"], source);
    let explicit = linked(
        &["-a", "m68k", "-d", "gas", "--oformat", "amigahunk"],
        source,
    );
    assert_eq!(image, explicit);
    let words: Vec<_> = image
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_be_bytes(*w))
        .collect();
    // AmigaDOS HUNK_HEADER, no resident libraries, two hunks numbered 0
    // and 1, with sizes in longwords. HUNK_CODE holds the instructions.
    assert_eq!(&words[..10], &[1011, 0, 2, 0, 1, 2, 1, 1001, 2, 0x70004e75]);
    // HUNK_RELOC32 adds the start of hunk 1 to the longword at offset 4.
    assert_eq!(&words[10..16], &[0, 1004, 1, 1, 4, 0]);
    assert!(words.windows(4).any(|w| w == [1010, 1002, 1, 0x12345678]));
    assert_eq!(words.last(), Some(&1010)); // HUNK_END
}

#[test]
fn firmware_modes_reject_incompatible_arguments_and_failed_links() {
    for flags in [
        &["-f", "srec"][..],
        &["--oformat", "binary"],
        &["--link", "-f", "coff", "--oformat=ihex"],
        &["--link", "-f", "bin", "--oformat=srec"],
        &["--link", "-f", "hunk", "-a", "i386"],
        &["--link", "-f", "ihex", "-pie"],
        &["--link", "-f", "bin", "-shared"],
        &["--link", "-f", "srec", "--dynamic-linker", "ld.so"],
        &["--link", "-f", "win32", "-T", "tests/cli/rom.ld"],
        &["--link", "--oformat", "unknown"],
        &["--link", "--script=tests/cli/does-not-exist.ld"],
    ] {
        let mut args = flags.to_vec();
        args.extend(["-o", "-", "-"]);
        let result = pipe(&args, b".globl _start\n_start: .long 1\n");
        assert!(!result.status.success(), "{args:?}");
        assert!(result.stdout.is_empty(), "{args:?}");
        assert!(!result.stderr.is_empty(), "{args:?}");
    }
}
