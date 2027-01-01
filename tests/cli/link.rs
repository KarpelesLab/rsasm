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
