//! Linking assembled objects into a program with qld.

#![cfg(all(feature = "link", feature = "x86"))]

mod common;
use common::*;

use rsasm::diag::DiagBag;
use rsasm::link::{self, Kind, Options};
use rsasm::output::{self, Format};

/// The example from the README: a freestanding Linux program that writes a
/// line and exits, with an entry point and no dependency on a runtime.
const HELLO: &str = r#"
        .section .rodata
msg:    .ascii  "Hello from rsasm!\n"
msglen = . - msg

        .text
        .globl  _start
_start:
        movq    $1, %rax
        movq    $1, %rdi
        leaq    msg(%rip), %rsi
        movq    $msglen, %rdx
        syscall

        movq    $60, %rax
        xorq    %rdi, %rdi
        syscall
"#;

/// Assembles `src` for x86-64 and returns the ELF object bytes.
fn object(src: &str) -> Vec<u8> {
    let asm = assemble_for("x86-64", src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    output::elf::build(&asm).expect("ELF output")
}

fn u16at(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}
fn u32at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}
fn u64at(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

/// Checks the ELF header of a 64-bit little-endian executable and returns
/// its entry address. The field offsets and the constants are the ones in
/// the ELF specification, not bytes read out of a particular image.
fn executable_header(image: &[u8], e_type: u16) -> u64 {
    assert!(image.len() > 64, "an ELF header is 64 bytes");
    assert_eq!(&image[..4], b"\x7fELF");
    assert_eq!(image[4], 2, "ELFCLASS64");
    assert_eq!(image[5], 1, "ELFDATA2LSB");
    assert_eq!(u16at(image, 16), e_type, "e_type");
    assert_eq!(u16at(image, 18), 62, "e_machine is EM_X86_64");
    let entry = u64at(image, 24);
    let phoff = u64at(image, 32) as usize;
    let phentsize = u16at(image, 54) as usize;
    let phnum = u16at(image, 56) as usize;
    assert!(phnum > 0, "an executable has program headers");
    // PT_LOAD is 1: without one there is nothing for a loader to map.
    let loads = (0..phnum)
        .map(|i| u32at(image, phoff + i * phentsize))
        .filter(|&p_type| p_type == 1)
        .count();
    assert!(loads > 0, "at least one PT_LOAD");
    entry
}

/// The program header of type `p_type`, if the image has one.
fn segment(image: &[u8], p_type: u32) -> Option<usize> {
    let phoff = u64at(image, 32) as usize;
    let phentsize = u16at(image, 54) as usize;
    let phnum = u16at(image, 56) as usize;
    (0..phnum)
        .map(|i| phoff + i * phentsize)
        .find(|&at| u32at(image, at) == p_type)
}

#[test]
fn links_a_freestanding_program_in_memory() {
    let mut diags = DiagBag::new();
    let image = link::link(
        vec![("hello.o".to_string(), object(HELLO))],
        &Options::new(),
        &mut diags,
    )
    .expect("the link succeeds");
    assert!(!diags.has_errors(), "{}", diags.len());

    // ET_EXEC is 2: a static executable is linked at a fixed address.
    let entry = executable_header(&image, 2);
    assert_ne!(entry, 0, "the entry point is `_start`, which is defined");
    // Nothing completes a static executable, so it names no interpreter.
    // PT_INTERP is 3.
    assert!(segment(&image, 3).is_none(), "no PT_INTERP");
}

/// Translate a linked virtual address through its file-backed PT_LOAD.
fn mapped_offset(image: &[u8], address: u64) -> usize {
    let phoff = u64at(image, 32) as usize;
    let phentsize = u16at(image, 54) as usize;
    let phnum = u16at(image, 56) as usize;
    for ph in (0..phnum).map(|i| phoff + i * phentsize) {
        if u32at(image, ph) == 1
            && let Some(offset) = address.checked_sub(u64at(image, ph + 16))
            && offset < u64at(image, ph + 32)
        {
            return (u64at(image, ph + 8) + offset) as usize;
        }
    }
    panic!("address {address:#x} is outside the loadable image");
}

#[test]
fn cli_links_apx_got_references_without_losing_register_bits() {
    let base = std::env::temp_dir().join(format!("rsasm-link-{}-apx", std::process::id()));
    let source = base.with_extension("s");
    std::fs::write(
        &source,
        ".globl _start
_start: movq sym@GOTPCREL(%rip), %r17
        movq sym@GOTPCREL(%rip), %r28
        addq sym@GOTPCREL(%rip), %r17
        {nf} addq sym@GOTPCREL(%rip), %r24
        ret
.data
.globl sym
sym:    .quad 0x1122334455667788
",
    )
    .unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
        .args(["-a", "x86-64", "--link", "-o"])
        .arg(&base)
        .arg(&source)
        .output()
        .unwrap();
    std::fs::remove_file(source).unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let image = std::fs::read(&base).unwrap();
    std::fs::remove_file(base).unwrap();
    let entry = executable_header(&image, 2);
    let code = &image[mapped_offset(&image, entry)..];

    // Intel APX Architecture Specification, REX2 and extended EVEX.
    // ModRM.reg is extended by R4 and R3, inverted in EVEX.
    for (i, op, reg) in [(0, 0x8d, 17), (8, 0x8d, 28), (16, 0x03, 17)] {
        assert_eq!(code[i], 0xd5);
        let rex2 = code[i + 1];
        assert_eq!(rex2 & 0x88, 0x08, "map 0, W=1");
        assert_eq!(code[i + 2], op);
        let modrm = code[i + 3];
        assert_eq!(modrm & 0xc7, 5, "RIP-relative");
        let dst = ((rex2 & 0x40) >> 2) | ((rex2 & 4) << 1) | ((modrm >> 3) & 7);
        assert_eq!(dst, reg);
    }
    assert_eq!(code[24], 0x62);
    let p0 = code[25];
    assert_eq!(p0 & 7, 4, "APX map 4");
    assert_eq!(code[26] & 0x80, 0x80, "W=1");
    assert_eq!(code[27] & 0x14, 4, "NF=1, ND=0");
    assert_eq!(code[28], 3, "ADD");
    assert_eq!(code[29] & 0xc7, 5, "RIP-relative");
    let dst = (!p0 & 0x10) | ((!p0 & 0x80) >> 4) | ((code[29] >> 3) & 7);
    assert_eq!(dst, 24);

    // AMD64 psABI §4.4.1. A relaxed LEA addresses the symbol directly.
    // Each ADD still addresses the GOT slot containing that symbol's address.
    let target = |end: usize| {
        let disp = u32at(code, end - 4) as i32;
        (entry + end as u64).wrapping_add_signed(i64::from(disp))
    };
    let symbol = target(8);
    assert_eq!(target(16), symbol);
    assert_eq!(
        u64at(&image, mapped_offset(&image, symbol)),
        0x1122334455667788
    );
    let got = target(24);
    assert_eq!(target(34), got);
    assert_eq!(u64at(&image, mapped_offset(&image, got)), symbol);
}

#[test]
fn an_empty_gnu_stack_section_sets_the_stack_permissions() {
    for (flags, permissions) in [("", 6), ("x", 7)] {
        let src =
            format!(".globl _start\n_start: ret\n.section .note.GNU-stack,\"{flags}\",@progbits\n");
        let image = link::link(
            vec![("entry.o".to_string(), object(&src))],
            &Options::new(),
            &mut DiagBag::new(),
        )
        .expect("the link succeeds");
        let stack = segment(&image, 0x6474_e551).expect("PT_GNU_STACK");
        assert_eq!(u32at(&image, stack + 4), permissions);
    }
}

#[test]
fn a_named_entry_symbol_is_used() {
    let src = "\
        .text\n\
        .globl begin\n\
begin:  movq $60, %rax\n\
        xorq %rdi, %rdi\n\
        syscall\n";
    let mut diags = DiagBag::new();
    let image = link::link(
        vec![("begin.o".to_string(), object(src))],
        &Options::new().with_entry("begin"),
        &mut diags,
    )
    .expect("the link succeeds");
    assert_ne!(executable_header(&image, 2), 0);
}

#[test]
fn a_position_independent_executable_is_et_dyn() {
    let mut diags = DiagBag::new();
    let image = link::link(
        vec![("hello.o".to_string(), object(HELLO))],
        &Options::new().with_kind(Kind::Pie),
        &mut diags,
    )
    .expect("the link succeeds");
    // ET_DYN is 3, which is what both a PIE and a shared library are.
    executable_header(&image, 3);
}

#[test]
fn an_undefined_symbol_is_an_rsasm_diagnostic() {
    let src = "\
        .text\n\
        .globl _start\n\
_start: callq nowhere\n";
    let mut diags = DiagBag::new();
    let error = link::link(
        vec![("undef.o".to_string(), object(src))],
        &Options::new(),
        &mut diags,
    )
    .expect_err("the link fails");
    assert!(diags.has_errors(), "the failure reached the diag bag");
    let rendered = diags.render(&rsasm::source::SourceMap::new(), false);
    assert!(rendered.contains("nowhere"), "{rendered}");
    assert!(rendered.starts_with("error: "), "{rendered}");
    assert!(!error.to_string().is_empty());
}

#[test]
fn link_targets_depend_on_the_object_format() {
    for machine in [3, 4, 21, 40, 62, 183, 243] {
        assert!(link::supports(Format::Elf, machine));
        assert_eq!(
            link::supports(Format::Coff, machine),
            matches!(machine, 3 | 62 | 183)
        );
        assert_eq!(
            link::supports(Format::MachO, machine),
            matches!(machine, 62 | 183)
        );
    }
    assert!(!link::supports(Format::Elf, 20)); // EM_PPC, 32-bit PowerPC
    assert!(!link::supports(Format::Binary, 62));
    let err = link::link(
        vec![],
        &Options::new().with_target(Format::Coff, 243),
        &mut DiagBag::new(),
    )
    .unwrap_err();
    assert!(err.message.contains("unsupported link target"));
}

#[test]
fn links_a_pe32_plus_image() {
    let arch = rsasm::arch::lookup("x86-64").expect("the x86 backend");
    let options = rsasm::assembler::Options::new().with_format(Format::Coff);
    let mut asm = rsasm::assembler::Assembler::new(arch, options);
    asm.assemble_str(
        "start.s",
        ".text\n.globl mainCRTStartup\nmainCRTStartup:\n xorl %eax, %eax\n ret\n",
    );
    assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
    let obj = output::coff::build(&asm).expect("COFF output");

    let mut diags = DiagBag::new();
    let image = link::link(
        vec![("start.o".to_string(), obj)],
        &Options::new().with_target(Format::Coff, 62),
        &mut diags,
    )
    .expect("the link succeeds");

    // The DOS stub, then the PE signature it points at, then the optional
    // header: all offsets and constants from the PE specification.
    assert_eq!(&image[..2], b"MZ");
    let pe = u32at(&image, 0x3c) as usize;
    assert_eq!(&image[pe..pe + 4], b"PE\0\0");
    assert_eq!(u16at(&image, pe + 4), 0x8664, "IMAGE_FILE_MACHINE_AMD64");
    let optional = pe + 24;
    assert_eq!(u16at(&image, optional), 0x20b, "PE32+");
    assert_ne!(u32at(&image, optional + 16), 0, "AddressOfEntryPoint");
}

/// Check the decoded offsets in the linked instructions against the
/// template the Windows loader copies for each thread.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_tls_access_reaches_the_variable_in_the_linked_template() {
    let arch = rsasm::arch::lookup("aarch64").unwrap();
    let options = rsasm::assembler::Options::new().with_format(Format::Coff);
    let mut asm = rsasm::assembler::Assembler::new(arch, options);
    asm.assemble_str(
        "tls.s",
        r#"
        .text
        .globl mainCRTStartup
mainCRTStartup:
        add x1, x0, :secrel_hi12:counter
        add x2, x1, :secrel_lo12:counter
        ldr w0, [x1, :secrel_lo12:counter]
        ret
        .data
_tls_index: .long 0
        .section .tls,"dw"
begin:  .space 0x1010
        .section .tls$,"dw"
counter: .long 0x12345678
        .section .tls$ZZZ,"dw"
end:    .byte 0
        .section .rdata,"dr"
        .globl _tls_used
_tls_used:
        .quad begin, end, _tls_index, callbacks
        .long 0, 0
callbacks: .quad 0
"#,
    );
    assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
    let image = link::link(
        vec![("tls.obj".to_string(), output::coff::build(&asm).unwrap())],
        &Options::new().with_target(Format::Coff, 183),
        &mut DiagBag::new(),
    )
    .expect("ARM64 TLS link");
    let pe = u32at(&image, 0x3c) as usize;
    let optional = pe + 24;
    let base = u64at(&image, optional + 24);
    let headers = optional + u16at(&image, pe + 20) as usize;
    let file_offset = |rva: u32| {
        for i in 0..u16at(&image, pe + 6) as usize {
            let sh = headers + 40 * i;
            if let Some(offset) = rva.checked_sub(u32at(&image, sh + 12))
                && offset < u32at(&image, sh + 16)
            {
                return (u32at(&image, sh + 20) + offset) as usize;
            }
        }
        panic!("unmapped PE RVA {rva:#x}");
    };
    let code = file_offset(u32at(&image, optional + 16));
    let imm = |at| (u32at(&image, code + at) >> 10) & 0xfff;
    assert_ne!(u32at(&image, code) & (1 << 22), 0);
    let offset = (imm(0) << 12) + imm(4);
    assert_eq!(offset, 0x1010);
    assert_eq!(imm(4), imm(8) * 4);
    // PE32+ directory index 9 points to IMAGE_TLS_DIRECTORY64.
    let tls = file_offset(u32at(&image, optional + 112 + 8 * 9));
    let start = u64at(&image, tls);
    assert_eq!(u64at(&image, tls + 8) - start, 0x1014);
    assert_eq!(
        u32at(&image, file_offset((start - base) as u32 + offset)),
        0x12345678
    );
}

/// Write and run a freshly linked image on the host kernel.
#[cfg(all(unix, target_os = "linux", target_arch = "x86_64"))]
fn run_image(name: &str, image: &[u8]) -> std::process::Output {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(format!("rsasm-link-{}-{name}", std::process::id()));
    std::fs::write(&path, image).expect("write the image");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("make it executable");

    // A concurrent fork can briefly hold the writable descriptor until
    // exec closes it. Retry only ETXTBSY, before the program has started.
    let mut command = std::process::Command::new(&path);
    let mut result = command.output();
    for delay in [1, 2, 4, 8, 16] {
        if !matches!(&result, Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(delay));
        result = command.output();
    }
    let _ = std::fs::remove_file(&path);
    result.expect("run the linked program")
}

/// The same program the `cli_smoke` CI job assembles, links and runs, with
/// the link done in this process instead of by GNU ld. The bytes being a
/// well-formed ELF image is one thing; the kernel agreeing to run it, and
/// the program printing what it was written to print, is another.
#[test]
#[cfg(all(unix, target_os = "linux", target_arch = "x86_64"))]
fn the_linked_program_runs() {
    let mut diags = DiagBag::new();
    let image = link::link(
        vec![("hello.o".to_string(), object(HELLO))],
        &Options::new(),
        &mut diags,
    )
    .expect("the link succeeds");
    let out = run_image("hello", &image);
    assert!(out.status.success(), "{:?}", out.status);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "Hello from rsasm!\n");
}

/// A directory holding glibc's startup files and `libc.so`, if the host has
/// one where this test knows to look.
#[cfg(all(unix, target_os = "linux", target_arch = "x86_64"))]
fn glibc_dir() -> Option<std::path::PathBuf> {
    [
        "/usr/lib64",
        "/usr/lib/x86_64-linux-gnu",
        "/lib/x86_64-linux-gnu",
        "/usr/lib",
    ]
    .into_iter()
    .map(std::path::PathBuf::from)
    .find(|dir| dir.join("crt1.o").is_file() && dir.join("libc.so").exists())
}

/// A dynamic link against the system libc. Unlike every other test here it
/// reads files the host may not have — the startup objects, `libc.so` and
/// the program interpreter belong to glibc, not to rsasm — so it skips
/// rather than fails when they are missing.
#[test]
#[cfg(all(unix, target_os = "linux", target_arch = "x86_64"))]
fn links_against_the_system_libc() {
    const INTERPRETER: &str = "/lib64/ld-linux-x86-64.so.2";
    let Some(dir) = glibc_dir() else {
        eprintln!("skipping: no glibc startup files on this host");
        return;
    };
    if !std::path::Path::new(INTERPRETER).exists() {
        eprintln!("skipping: no {INTERPRETER} on this host");
        return;
    }
    let src = "\
        .section .rodata\n\
msg:    .asciz \"Hello from rsasm and libc!\"\n\
        .text\n\
        .globl main\n\
main:   subq $8, %rsp\n\
        leaq msg(%rip), %rdi\n\
        call puts@PLT\n\
        xorl %eax, %eax\n\
        addq $8, %rsp\n\
        ret\n";
    // The startup files bracket the program: `crt1.o` defines `_start` and
    // calls `main`, and `crti.o` and `crtn.o` are the two halves of the
    // `.init` and `.fini` sections glibc expects around it.
    let options = Options::new()
        .with_kind(Kind::Executable)
        .with_dynamic_linker(INTERPRETER)
        .with_search_path(&dir)
        .with_library(":crt1.o")
        .with_library(":crti.o")
        .with_library("c")
        .with_library(":crtn.o");
    let mut diags = DiagBag::new();
    let image = match link::link(
        vec![("main.o".to_string(), object(src))],
        &options,
        &mut diags,
    ) {
        Ok(image) => image,
        Err(error) => {
            let rendered = diags.render(&rsasm::source::SourceMap::new(), false);
            panic!("the dynamic link failed: {error}\n{rendered}");
        }
    };
    // ET_EXEC, with an interpreter for the loader to hand it to. PT_INTERP
    // is 3.
    executable_header(&image, 2);
    assert!(segment(&image, 3).is_some(), "PT_INTERP");

    let out = run_image("libc", &image);
    assert!(out.status.success(), "{:?}", out.status);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Hello from rsasm and libc!\n"
    );
}

#[test]
fn large_common_resolves_and_coalesces_in_the_builtin_linker() {
    let first = object(".largecomm buffer,8,16\n.globl _start\n_start: .quad buffer\n.quad other");
    let second = object(".largecomm buffer,1024,256\n.globl other\nother: .quad buffer");
    let mut diags = DiagBag::new();
    let image = link::link(
        vec![("a.o".into(), first), ("b.o".into(), second)],
        &Options::new(),
        &mut diags,
    )
    .unwrap();
    assert!(!diags.has_errors());
    let entry = mapped_offset(&image, executable_header(&image, 2));
    let buffer = u64at(&image, entry);
    let other = mapped_offset(&image, u64at(&image, entry + 8));
    assert_ne!(buffer, 0);
    assert_eq!(buffer % 256, 0);
    assert_eq!(buffer, u64at(&image, other));
}
