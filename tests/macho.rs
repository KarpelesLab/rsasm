//! Mach-O objects, checked against Apple headers and llvm-mc fixtures.
//!
//! Every hex fixture below is what `llvm-mc 22 -filetype=obj` wrote for
//! the same source with the triple named in the test, dumped as hex; none was
//! written by hand. `tools/macho-diff/run.sh` checks many more cases the same
//! way, and these keep the important ones checked where llvm-mc is not
//! installed.

mod common;

#[allow(unused_imports)]
use rsasm::arch;
#[allow(unused_imports)]
use rsasm::assembler::{Assembler, Options};
use rsasm::output::{self, Format};

/// Assembles `src` for `arch` as a Mach-O object.
#[allow(dead_code)]
fn macho_for(arch: &str, src: &str) -> Result<Vec<u8>, String> {
    macho_for_triple(arch, None, src)
}

/// The same, for a target triple naming a deployment version: what it names
/// decides the object's version load command and whether the linker is given
/// a compact unwind table.
#[allow(dead_code)]
fn macho_for_triple(arch: &str, triple: Option<&str>, src: &str) -> Result<Vec<u8>, String> {
    let a = arch::lookup(arch).unwrap_or_else(|| panic!("no `{arch}` backend in this build"));
    let mut options = Options::new().with_format(Format::MachO);
    if let Some(triple) = triple {
        options = options.with_target_triple(triple);
    }
    let mut asm = Assembler::new(a, options);
    asm.assemble_str("test.s", src);
    if !asm.finish() || asm.diags.has_errors() {
        return Err(asm.diags.render(&asm.sm, false));
    }
    output::macho::build(&asm).map_err(|e| e.to_string())
}

#[allow(dead_code)]
fn unhex(lines: &[&str]) -> Vec<u8> {
    lines
        .iter()
        .flat_map(|l| l.split_whitespace())
        .map(|b| u8::from_str_radix(b, 16).expect("hex byte"))
        .collect()
}

/// Asserts that `src` assembles to exactly the object llvm-mc wrote for it,
/// showing where the two first differ otherwise.
#[allow(dead_code)]
fn assert_object(arch: &str, src: &str, expected: &[&str]) {
    assert_bytes(macho_for(arch, src), expected);
}

/// The same, for a target triple naming a deployment version.
#[allow(dead_code)]
fn assert_object_for(arch: &str, triple: &str, src: &str, expected: &[&str]) {
    assert_bytes(macho_for_triple(arch, Some(triple), src), expected);
}

fn assert_bytes(object: Result<Vec<u8>, String>, expected: &[&str]) {
    let got = object.unwrap_or_else(|e| panic!("assembly failed:\n{e}"));
    let want = unhex(expected);
    if got != want {
        let at = got
            .iter()
            .zip(&want)
            .position(|(a, b)| a != b)
            .unwrap_or(got.len().min(want.len()));
        panic!(
            "object differs from llvm-mc's at byte {at:#x} (lengths {} and {})\n  rsasm:   {}\n  llvm-mc: {}",
            got.len(),
            want.len(),
            common::hex(&got[at.min(got.len())..(at + 32).min(got.len())]),
            common::hex(&want[at.min(want.len())..(at + 32).min(want.len())]),
        );
    }
}

#[test]
fn darwin_triples_choose_mach_o() {
    assert_eq!(Format::for_target("apple-macos"), Format::MachO);
    assert_eq!(Format::for_target("apple-darwin23.1.0"), Format::MachO);
    assert_eq!(Format::for_target("unknown-linux-gnu"), Format::Elf);
    assert_eq!(Format::from_name("macho"), Some(Format::MachO));
}

#[cfg(any(feature = "x86", feature = "aarch64"))]
fn command64(b: &[u8], kind: usize) -> usize {
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let mut at = 32; // mach_header_64
    for _ in 0..word(16) {
        if word(at) == kind {
            return at;
        }
        at += word(at + 4);
    }
    panic!("missing load command {kind:#x}")
}

/// Read the load command independently of the assembler's deployment parser.
#[cfg(any(feature = "x86", feature = "aarch64"))]
fn deployment(arch: &str, triple: &str, src: &str) -> Option<(u32, u32, u32, u32)> {
    let b = macho_for_triple(arch, Some(triple), src).unwrap();
    let word = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let mut at = if b[0] == 0xcf { 32 } else { 28 };
    let mut found = None;
    for _ in 0..word(16) {
        let cmd = word(at);
        if cmd == 0x32 {
            assert!(found.is_none());
            found = Some((cmd, word(at + 8), word(at + 12), word(at + 16)));
        } else if matches!(cmd, 0x24 | 0x25 | 0x2f | 0x30) {
            assert!(found.is_none());
            found = Some((cmd, 0, word(at + 8), word(at + 12)));
        }
        at += word(at + 4) as usize;
    }
    found
}

#[cfg(feature = "aarch64")]
#[test]
fn arm64_darwin_deployment_platforms_and_minimum_versions() {
    for (suffix, platform, version) in [
        ("macos10.6", 1, 0x0b0000),
        ("darwin25", 1, 0x1a0000),
        ("ios17.2.3", 2, 0x110203),
        ("tvos12", 3, 0x0c0000),
        ("watchos11", 4, 0x1a0000),
        ("bridgeos4", 5, 0x040000),
        ("ios13-macabi", 6, 0x0e0000),
        ("ios12-simulator", 7, 0x0e0000),
        ("tvos13-simulator", 8, 0x0e0000),
        ("watchos5-simulator", 9, 0x070000),
        ("driverkit19", 10, 0x140000),
        ("xros1.1", 11, 0x010100),
        ("visionos2.0-simulator", 12, 0x020000),
    ] {
        let triple = format!("arm64-apple-{suffix}");
        assert_eq!(
            deployment("aarch64", &triple, "ret"),
            Some((0x32, platform, version, 0)),
            "{triple}"
        );
    }
    for os in ["ios", "watchos-simulator", "tvos0", "xros"] {
        assert_eq!(
            deployment("aarch64", &format!("arm64-apple-{os}"), "ret"),
            None
        );
    }
    // The directive replaces both the triple's platform and version.
    assert_eq!(
        deployment(
            "aarch64",
            "arm64-apple-ios17",
            ".build_version tvos, 14, 2 sdk_version 15, 0\nret"
        ),
        Some((0x32, 3, 0x0e0200, 0x0f0000))
    );
}

#[cfg(feature = "x86")]
#[test]
fn apple_platform_version_cutovers_and_simulator_unwind() {
    for (suffix, command, platform, version) in [
        ("ios11.4-simulator", 0x25, 0, 0x0b0400),
        ("ios12-simulator", 0x32, 7, 0x0c0000),
        ("tvos11", 0x2f, 0, 0x0b0000),
        ("tvos12", 0x32, 3, 0x0c0000),
        ("watchos4", 0x30, 0, 0x040000),
        ("watchos5", 0x32, 4, 0x050000),
        ("ios13-macabi", 0x32, 6, 0x0d0000),
    ] {
        let triple = format!("i386-apple-{suffix}");
        assert_eq!(
            deployment("i386", &triple, "nop"),
            Some((command, platform, version, 0)),
            "{triple}"
        );
    }
    let code = ".cfi_startproc\npushq %rbp\n.cfi_def_cfa_offset 16\nret\n.cfi_endproc\n";
    for (os, compact, eh) in [
        ("ios", true, true),
        ("ios17-simulator", true, false),
        ("watchos8", false, true),
    ] {
        let triple = format!("x86_64-apple-{os}");
        let b = macho_for_triple("x86-64", Some(&triple), code).unwrap();
        for (section, present) in [("__compact_unwind", compact), ("__eh_frame", eh)] {
            assert_eq!(
                b.windows(section.len()).any(|w| w == section.as_bytes()),
                present,
                "{triple} {section}"
            );
        }
    }
    for os in [
        "ios65536",
        "macos12.256",
        "tvos14.1.256",
        "darwin4294967295",
        "ios15..4",
    ] {
        let triple = format!("x86_64-apple-{os}");
        let err = macho_for_triple("x86-64", Some(&triple), "nop").unwrap_err();
        assert!(err.contains("deployment version"), "{triple} {err}");
    }
}

/// A C `main` calling `printf` with a string literal.
#[cfg(feature = "x86")]
#[test]
fn x86_64_hello_as_clang_writes_it() {
    let src = r#"	.section	__TEXT,__text,regular,pure_instructions
	.build_version macos, 14, 0	sdk_version 14, 4
	.globl	_main
	.p2align	4, 0x90
_main:
	pushq	%rbp
	movq	%rsp, %rbp
	leaq	L_.str(%rip), %rdi
	movb	$0, %al
	callq	_printf
	xorl	%eax, %eax
	popq	%rbp
	retq
	.section	__TEXT,__cstring,cstring_literals
L_.str:
	.asciz	"Hello, %s!\n"
.subsections_via_symbols
"#;
    assert_object(
        "x86-64",
        src,
        &[
            "cf fa ed fe 07 00 00 01 03 00 00 00 01 00 00 00",
            "04 00 00 00 68 01 00 00 00 20 00 00 00 00 00 00",
            "19 00 00 00 e8 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "22 00 00 00 00 00 00 00 88 01 00 00 00 00 00 00",
            "22 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "02 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "16 00 00 00 00 00 00 00 88 01 00 00 04 00 00 00",
            "b0 01 00 00 02 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 63 73 74 72 69 6e",
            "67 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 16 00 00 00 00 00 00 00",
            "0c 00 00 00 00 00 00 00 9e 01 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 32 00 00 00 18 00 00 00",
            "01 00 00 00 00 00 0e 00 00 04 0e 00 00 00 00 00",
            "02 00 00 00 18 00 00 00 c0 01 00 00 02 00 00 00",
            "e0 01 00 00 10 00 00 00 0b 00 00 00 50 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 01 00 00 00",
            "01 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 55 48 89 e5 48 8d 3d 0b",
            "00 00 00 b0 00 e8 00 00 00 00 31 c0 5d c3 48 65",
            "6c 6c 6f 2c 20 25 73 21 0a 00 00 00 00 00 00 00",
            "0e 00 00 00 01 00 00 2d 07 00 00 00 02 00 00 15",
            "01 00 00 00 0f 01 00 00 00 00 00 00 00 00 00 00",
            "07 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00",
            "00 5f 6d 61 69 6e 00 5f 70 72 69 6e 74 66 00 00",
        ],
    );
}

/// Every x86-64 relocation type, local and external relocations, and the field biases.
#[cfg(feature = "x86")]
#[test]
fn x86_64_relocation_kinds() {
    let src = r#"	.text
	.globl	_f
_f:
	callq	_ext
	jmp	_g
	leaq	_ext+8(%rip), %rax
	movl	$1, _ext(%rip)
	movw	$1, _ext(%rip)
	cmpb	$1, Lt(%rip)
	movq	_ext@GOTPCREL(%rip), %rax
	pushq	_ext@GOTPCREL(%rip)
	movl	$_ext, %eax
	movabsq	$_g, %rcx
	leaq	Ls(%rip), %rdi
	movb	$0, Ls2(%rip)
_g:
	nop
Lt:
	ret
	.cstring
Ls:
	.asciz	"a"
Ls2:
	.asciz	"b"
	.data
_d:
	.quad	_ext
	.long	_g - _f
	.quad	Lt
	.long	_ext@GOTPCREL
	.long	_later - _d
_later:
	.long	0
"#;
    assert_object(
        "x86-64",
        src,
        &[
            "cf fa ed fe 07 00 00 01 03 00 00 00 01 00 00 00",
            "03 00 00 00 a0 01 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 38 01 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "7b 00 00 00 00 00 00 00 c0 01 00 00 00 00 00 00",
            "7b 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "03 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "57 00 00 00 00 00 00 00 c0 01 00 00 00 00 00 00",
            "40 02 00 00 0c 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 63 73 74 72 69 6e",
            "67 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 57 00 00 00 00 00 00 00",
            "04 00 00 00 00 00 00 00 17 02 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 64 61 74 61 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 5b 00 00 00 00 00 00 00",
            "20 00 00 00 00 00 00 00 1b 02 00 00 00 00 00 00",
            "a0 02 00 00 07 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 18 00 00 00",
            "d8 02 00 00 06 00 00 00 38 03 00 00 20 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 04 00 00 00",
            "04 00 00 00 01 00 00 00 05 00 00 00 01 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "e8 00 00 00 00 e9 00 00 00 00 48 8d 05 08 00 00",
            "00 c7 05 fc ff ff ff 01 00 00 00 66 c7 05 fe ff",
            "ff ff 01 00 80 3d 00 00 00 00 01 48 8b 05 00 00",
            "00 00 ff 35 00 00 00 00 b8 00 00 00 00 48 b9 00",
            "00 00 00 00 00 00 00 48 8d 3d 09 00 00 00 c6 05",
            "ff ff ff ff 00 90 c3 61 00 62 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 01 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "50 00 00 00 01 00 00 6d 4a 00 00 00 02 00 00 15",
            "3f 00 00 00 00 00 00 0e 39 00 00 00 05 00 00 0c",
            "34 00 00 00 05 00 00 4d 2e 00 00 00 05 00 00 3d",
            "26 00 00 00 00 00 00 6d 1e 00 00 00 05 00 00 7d",
            "13 00 00 00 05 00 00 8d 0d 00 00 00 05 00 00 1d",
            "06 00 00 00 00 00 00 2d 01 00 00 00 05 00 00 2d",
            "18 00 00 00 02 00 00 5c 18 00 00 00 03 00 00 0c",
            "14 00 00 00 05 00 00 4d 0c 00 00 00 00 00 00 0e",
            "08 00 00 00 04 00 00 5c 08 00 00 00 00 00 00 0c",
            "00 00 00 00 05 00 00 0e 0d 00 00 00 0e 01 00 00",
            "55 00 00 00 00 00 00 00 16 00 00 00 0e 02 00 00",
            "59 00 00 00 00 00 00 00 13 00 00 00 0e 03 00 00",
            "5b 00 00 00 00 00 00 00 06 00 00 00 0e 03 00 00",
            "77 00 00 00 00 00 00 00 10 00 00 00 0f 01 00 00",
            "00 00 00 00 00 00 00 00 01 00 00 00 01 00 00 00",
            "00 00 00 00 00 00 00 00 00 5f 65 78 74 00 5f 6c",
            "61 74 65 72 00 5f 67 00 5f 66 00 5f 64 00 4c 73",
            "32 00 00 00 00 00 00 00",
        ],
    );
}

/// A switch whose table is data in code, with the region in `LC_DATA_IN_CODE`.
#[cfg(feature = "x86")]
#[test]
fn x86_64_jump_table_in_a_data_region() {
    let src = r#"	.text
	.globl	_classify
_classify:
	cmpl	$2, %edi
	ja	Ldefault
	movl	%edi, %eax
	leaq	Ltable(%rip), %rcx
	movslq	(%rcx,%rax,4), %rax
	addq	%rcx, %rax
	jmpq	*%rax
L0:
	movl	$10, %eax
	retq
L1:
	movl	$20, %eax
	retq
Ldefault:
	movl	$-1, %eax
	retq
	.p2align	2, 0x90
	.data_region jt32
Ltable:
	.long	L0-Ltable
	.long	L1-Ltable
	.long	Ldefault-Ltable
	.end_data_region
"#;
    assert_object(
        "x86-64",
        src,
        &[
            "cf fa ed fe 07 00 00 01 03 00 00 00 01 00 00 00",
            "04 00 00 00 10 01 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 98 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "38 00 00 00 00 00 00 00 30 01 00 00 00 00 00 00",
            "38 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "01 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "38 00 00 00 00 00 00 00 30 01 00 00 02 00 00 00",
            "00 00 00 00 00 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 29 00 00 00 10 00 00 00",
            "68 01 00 00 08 00 00 00 02 00 00 00 18 00 00 00",
            "70 01 00 00 01 00 00 00 80 01 00 00 10 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 01 00 00 00 01 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "83 ff 02 77 1e 89 f8 48 8d 0d 1e 00 00 00 48 63",
            "04 81 48 01 c8 ff e0 b8 0a 00 00 00 c3 b8 14 00",
            "00 00 c3 b8 ff ff ff ff c3 90 90 90 eb ff ff ff",
            "f1 ff ff ff f7 ff ff ff 2c 00 00 00 0c 00 04 00",
            "01 00 00 00 0f 01 00 00 00 00 00 00 00 00 00 00",
            "00 5f 63 6c 61 73 73 69 66 79 00 00 00 00 00 00",
        ],
    );
}

#[cfg(feature = "x86")]
#[test]
fn mach_o_data_regions_check_the_final_offset_and_length() {
    let b = macho_for(
        "x86-64",
        ".text\nnop\n.data_region jt8\n.space 65535\n.end_data_region\n",
    )
    .unwrap();
    let command = command64(&b, 0x29);
    let at = u32::from_le_bytes(b[command + 8..command + 12].try_into().unwrap()) as usize;
    assert_eq!(&b[at..at + 8], &[1, 0, 0, 0, 255, 255, 2, 0]);
    for (src, message) in [
        (
            ".data_region\n.space 65535\n.p2align 2\n.end_data_region",
            "65535 bytes",
        ),
        (
            ".data_region\n.byte 1\n.data\n.byte 2\n.end_data_region",
            "same section",
        ),
        (
            ".bss\n.space 4294967296\n.data_region\n.space 4\n.end_data_region",
            "32 bits",
        ),
    ] {
        let err = macho_for("x86-64", src).unwrap_err();
        assert!(err.contains(message), "{src}: {err}");
    }
}

#[cfg(feature = "x86")]
#[test]
fn darwin_and_coff_padding_use_the_active_x86_code_mode() {
    let src = common::corpus_case(
        include_str!("../tools/macho-diff/x86-64-programs.txt"),
        "mode switches and explicit code alignment fills",
    );
    let expected = unhex(&[
        "90 8d b4 00 00 8d b4 00 00 8d b4 00 00 8d 74 00",
        "90 90 90 90 90 90 90 90 90 90 90 90 90 90 90 90",
        "90 66 66 66 66 66 66 2e 0f 1f 84 00 00 00 00 00",
        "90 90 90 90 90 90 90 90 90 90 90 90 90 90 90 90",
    ]);
    for arch in ["i386", "x86_64"] {
        for format in [Format::Coff, Format::MachO] {
            let mut asm = Assembler::new(
                arch::lookup(arch).unwrap(),
                Options::new().with_format(format),
            );
            asm.assemble_str("modes.s", src);
            assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
            assert_eq!(
                asm.section_bytes(rsasm::section::SectionId(0)),
                expected,
                "{arch} {format:?}"
            );
        }
    }
}

#[cfg(feature = "x86")]
#[test]
fn darwin_desc_replaces_the_current_symbol_attributes() {
    let src = common::corpus_case(
        include_str!("../tools/macho-diff/x86-64-programs.txt"),
        "explicit descriptors before and after definitions",
    );
    let b = macho_for("x86-64", src).unwrap();
    let symtab = command64(&b, 2);
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let descriptors: Vec<_> = (0..word(symtab + 12))
        .map(|i| {
            let offset = word(symtab + 8) + 16 * i + 6;
            u16::from_le_bytes(b[offset..offset + 2].try_into().unwrap())
        })
        .collect();
    // _constant, _entry, _a, _after, _alias, _alt, _before, _outside, _weak
    assert_eq!(
        descriptors,
        [1, 0x20, 0x20, 0x47, 0x40, 0x220, 0x40, 0x50, 0xffff]
    );
    for (src, msg) in [
        (".desc _x, 65536", "16 bits"),
        (".desc _x, -32769", "16 bits"),
        (".desc _x, _outside", "absolute"),
        (".desc _x", "expected `,`"),
        (".desc Lmissing, 1", "undefined assembler-local symbol"),
    ] {
        let err = macho_for("x86-64", src).unwrap_err();
        assert!(err.contains(msg), "{src}: {err}");
    }
}

#[cfg(feature = "x86")]
#[test]
fn darwin_symbol_declarations_keep_their_flags_without_references() {
    let source = common::corpus_case(
        include_str!("../tools/macho-diff/x86-64-programs.txt"),
        "Darwin symbol declarations and weak definitions",
    );
    let b = macho_for("x86_64", source).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let sym = command64(&b, 2); // LC_SYMTAB
    let entries = (0..word(sym + 12))
        .map(|i| {
            let at = word(sym + 8) + i * 16;
            let name = word(sym + 16) + word(at);
            let name = std::ffi::CStr::from_bytes_until_nul(&b[name..])
                .unwrap()
                .to_str()
                .unwrap();
            (name, b[at + 4], word(at + 4) >> 16)
        })
        .collect::<Vec<_>>();
    // n_type, n_desc from llvm-mc. A hideable weak definition carries
    // both weak bits, including when the declaration remains undefined.
    assert_eq!(
        entries,
        [
            ("_defined", 0xe, 0x20),
            ("_f", 0xf, 0xc0),
            ("_def", 1, 0x80),
            ("_entry", 1, 0x200),
            ("_g", 1, 0xc0),
            ("_hidden", 0x11, 0),
            ("_lazy", 1, 0x21),
            ("_now", 1, 0x20),
            ("_r", 1, 0x20),
            ("_ref", 1, 0x40),
            ("_resolve", 1, 0x100),
        ]
    );
    for src in [
        ".weak_def_can_be_hidden Ltmp\nLtmp: nop",
        ".globl Ltmp\nLtmp: nop",
    ] {
        assert!(
            macho_for("x86_64", src)
                .unwrap_err()
                .contains("non-local symbol")
        );
    }
}

/// Symbol attributes, zero-filled storage and section types.
#[cfg(feature = "x86")]
#[test]
fn x86_64_symbols_sections_and_storage() {
    let src = r#"	.text
	.globl	_zeta, _alpha
	.private_extern _hidden
	.weak_definition _weak
	.globl	_weak
	.weak_reference _maybe
_alpha:
	callq	_maybe
	retq
_hidden:
	nop
	.alt_entry _inside
_inside:
	retq
_weak:
	retq
_zeta:
	retq
	.lcomm	_small, 4, 2
	.zerofill __DATA,__common,_big,64,5
	.comm	_shared, 256, 4
_constant = 42
	.set	_flags, 0x10
	.literal8
	.quad	0x3ff0000000000000
	.section	__DATA,__mod_init_func,mod_init_funcs
	.p2align	3
	.quad	_alpha
	.section	__DATA,__objc_data,regular,no_dead_strip
	.byte	1
"#;
    assert_object(
        "x86-64",
        src,
        &[
            "cf fa ed fe 07 00 00 01 03 00 00 00 01 00 00 00",
            "03 00 00 00 90 02 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 28 02 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "80 00 00 00 00 00 00 00 b0 02 00 00 00 00 00 00",
            "21 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "06 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "0a 00 00 00 00 00 00 00 b0 02 00 00 00 00 00 00",
            "d8 02 00 00 01 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 62 73 73 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 24 00 00 00 00 00 00 00",
            "04 00 00 00 00 00 00 00 00 00 00 00 02 00 00 00",
            "00 00 00 00 00 00 00 00 01 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 63 6f 6d 6d 6f 6e",
            "00 00 00 00 00 00 00 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 40 00 00 00 00 00 00 00",
            "40 00 00 00 00 00 00 00 00 00 00 00 05 00 00 00",
            "00 00 00 00 00 00 00 00 01 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 6c 69 74 65 72 61",
            "6c 38 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 10 00 00 00 00 00 00 00",
            "08 00 00 00 00 00 00 00 c0 02 00 00 03 00 00 00",
            "00 00 00 00 00 00 00 00 04 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 6d 6f 64 5f 69 6e",
            "69 74 5f 66 75 6e 63 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 18 00 00 00 00 00 00 00",
            "08 00 00 00 00 00 00 00 c8 02 00 00 03 00 00 00",
            "e0 02 00 00 01 00 00 00 09 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 6f 62 6a 63 5f 64",
            "61 74 61 00 00 00 00 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 20 00 00 00 00 00 00 00",
            "01 00 00 00 00 00 00 00 d0 02 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 10 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 18 00 00 00",
            "e8 02 00 00 0b 00 00 00 98 03 00 00 50 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 05 00 00 00",
            "05 00 00 00 04 00 00 00 09 00 00 00 02 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "e8 00 00 00 00 c3 90 c3 c3 c3 00 00 00 00 00 00",
            "00 00 00 00 00 00 f0 3f 00 00 00 00 00 00 00 00",
            "01 00 00 00 00 00 00 00 01 00 00 00 09 00 00 2d",
            "00 00 00 00 05 00 00 0e 2c 00 00 00 0e 01 00 02",
            "07 00 00 00 00 00 00 00 1a 00 00 00 0e 02 00 00",
            "24 00 00 00 00 00 00 00 27 00 00 00 0e 03 00 00",
            "40 00 00 00 00 00 00 00 01 00 00 00 02 00 00 00",
            "2a 00 00 00 00 00 00 00 0b 00 00 00 02 00 20 00",
            "10 00 00 00 00 00 00 00 49 00 00 00 0f 01 00 00",
            "00 00 00 00 00 00 00 00 12 00 00 00 1f 01 00 00",
            "06 00 00 00 00 00 00 00 21 00 00 00 0f 01 80 00",
            "08 00 00 00 00 00 00 00 43 00 00 00 0f 01 00 00",
            "09 00 00 00 00 00 00 00 34 00 00 00 01 00 40 00",
            "00 00 00 00 00 00 00 00 3b 00 00 00 01 00 00 04",
            "00 01 00 00 00 00 00 00 00 5f 63 6f 6e 73 74 61",
            "6e 74 00 5f 66 6c 61 67 73 00 5f 68 69 64 64 65",
            "6e 00 5f 73 6d 61 6c 6c 00 5f 77 65 61 6b 00 5f",
            "62 69 67 00 5f 69 6e 73 69 64 65 00 5f 6d 61 79",
            "62 65 00 5f 73 68 61 72 65 64 00 5f 7a 65 74 61",
            "00 5f 61 6c 70 68 61 00",
        ],
    );
}

#[cfg(feature = "aarch64")]
#[test]
fn private_mach_o_aliases_use_their_base_atom_and_keep_the_offset() {
    let source = common::corpus_case(
        include_str!("../tools/macho-diff/arm64-programs.txt"),
        "private and public aliases across atoms",
    );
    let b = macho_for("arm64", source).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let info = command64(&b, 0x19) + 72 + 80;
    let data = word(info + 48) as usize;
    let values: Vec<_> = (0..8).map(|i| word(data + i * 4) as i32).collect();
    assert_eq!(values, [8, 10, 7, 0, -8, 8, -8, -8]);
    assert_eq!(word(info + 60), 10);
    let relocs = word(info + 56) as usize;
    let targets: Vec<_> = (0..10)
        .map(|i| word(relocs + i * 8 + 4) & 0xffffff)
        .collect();
    // _extra = 1, _after = 3, _before = 4, _visible = 5. Three pairs
    // cross atoms. The difference within _after needs no relocation.
    assert_eq!(targets, [3, 1, 3, 4, 4, 3, 5, 3, 3, 3]);
}

#[cfg(feature = "x86")]
#[test]
fn mach_o_relocations_preserve_full_width_addends_across_the_sign_bit() {
    let src = common::corpus_case(
        include_str!("../tools/macho-diff/x86-64-programs.txt"),
        "full-width signed relocation addends",
    );
    let b = macho_for("x86-64", src).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let data = command64(&b, 0x19) + 72 + 80;
    let start = word(data + 48) + 4;
    assert_eq!(word(data + 60), 7);
    let fields = [0, 8, 16, 24].map(|offset| {
        let i = start + offset;
        u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
    });
    let top = 1u64 << 63;
    assert_eq!(fields, [top - 1, top, top - 1, top - 28]);

    let src = common::corpus_case(
        include_str!("../tools/macho-diff/i386-programs.txt"),
        "full-width scattered relocation addends",
    );
    let b = macho_for("i386", src).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let data = 28 + 56 + 68;
    let start = word(data + 40) as usize;
    let fields = [4, 8, 12, 16, 20].map(|offset| word(start + offset) as i32);
    assert_eq!(fields, [3, -4, 3, -20, 0]);
    // An addend of 2^32 names the same 32-bit address. It needs an
    // ordinary section relocation, with the scattered flag clear.
    assert_eq!(word(word(data + 48) as usize), 20);
}

#[cfg(feature = "x86")]
#[test]
fn undefined_mach_o_private_symbols_are_reported_before_output() {
    for src in [
        ".long Lmissing\n.long Lmissing",
        ".long Lmissing-.",
        ".long _external-Lmissing",
        "call Lmissing",
        ".quad Lmissing-Lmissing",
        ".set _alias, Lmissing",
        ".set _alias, Lmissing+1",
        ".set _alias, Lmissing-Lmissing",
    ] {
        let options = Options::new().with_format(Format::MachO);
        let mut asm = Assembler::new(arch::lookup("x86-64").unwrap(), options);
        asm.assemble_str("private.s", src);
        assert!(!asm.finish(), "{src}");
        let msg = asm.diags.render(&asm.sm, false);
        assert_eq!(asm.diags.error_count(), 1, "{msg}");
        assert!(
            msg.contains("undefined assembler-local symbol `Lmissing`"),
            "{msg}"
        );
        assert!(msg.contains("private.s:1:"), "{msg}");
    }
    // A conditional lookup does not introduce the name. Forward labels
    // and names starting with .L are also legitimate in Mach-O.
    macho_for(
        "x86-64",
        ".ifdef Lmissing\n.byte 0\n.endif\n.quad Lend, .Lext\nLend: nop",
    )
    .unwrap();
}

#[cfg(feature = "x86")]
#[test]
fn mach_o_stub_sections_require_an_unsigned_32_bit_size() {
    for size in [0, 16, u32::MAX] {
        let src = format!(".section __TEXT,__stub,symbol_stubs,none,{size}");
        let b = macho_for("x86-64", &src).unwrap();
        let stub = command64(&b, 0x19) + 72 + 80;
        assert_eq!(&b[stub + 72..stub + 76], &size.to_le_bytes());
    }
    for (spec, message) in [
        ("symbol_stubs", "needs a stub size"),
        ("symbol_stubs,none,", "needs a stub size"),
        ("symbol_stubs,none,-1", "unsigned 32-bit"),
        ("symbol_stubs,none,4294967297", "unsigned 32-bit"),
        ("regular,none,4", "only a `symbol_stubs`"),
        ("non_lazy_symbol_pointers,none,4", "only a `symbol_stubs`"),
    ] {
        let src = format!(".section __TEXT,__stub,{spec}");
        let err = macho_for("x86-64", &src).unwrap_err();
        assert!(err.contains(message), "{src}: {err}");
    }
}

#[cfg(feature = "x86")]
#[test]
fn mach_o_zero_fill_uses_section_alignment_and_checks_object_widths() {
    let source = common::corpus_case(
        include_str!("../tools/macho-diff/x86-64-programs.txt"),
        "zero-fill alignment beyond the common exponent",
    );
    let b = macho_for("x86-64", source).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let text = command64(&b, 0x19) + 72;
    for (i, align) in [(1, 17), (2, 20), (3, 21)] {
        let section = text + i * 80;
        assert_eq!(word(section + 32), 1 << align);
        assert_eq!(word(section + 48), 0); // no file contents
        assert_eq!(word(section + 52), align);
    }
    let large = macho_for("x86-64", ".lcomm _large, 4294967296, 32").unwrap();
    assert!(large.len() < 1024);
    let section = command64(&large, 0x19) + 72 + 80;
    assert_eq!(
        &large[section + 40..section + 48],
        &(1u64 << 32).to_le_bytes()
    );

    for (arch, src, message) in [
        (
            "x86-64",
            ".zerofill __DATA,__data,_x,8",
            "zero-fill section",
        ),
        ("x86-64", ".zerofill __TEXT,__text", "zero-fill section"),
        ("x86-64", ".comm _x,4,16", "2^15"),
        ("x86-64", ".tbss _x,4,64", "2^63"),
        ("i386", ".lcomm _x,4,32", "2^31"),
        ("i386", ".comm _x,4294967296", "32-bit"),
        ("i386", ".lcomm _x,4294967296", "32-bit"),
        ("i386", ".lcomm _x,4294967295\n.tbss _y,1", "32-bit"),
        (
            "x86-64",
            ".lcomm _x,1,63\n.lcomm _y,1,63\n.lcomm _z,1,63",
            "size overflow",
        ),
        (
            "x86-64",
            "nop\n.lcomm _x,1,63\n.tbss _y,1,63",
            "address overflow",
        ),
    ] {
        let err = macho_for(arch, src).unwrap_err();
        assert!(err.contains(message), "{src}: {err}");
    }
}

#[cfg(feature = "x86")]
#[test]
fn mach_o_commons_stay_tentative_until_the_input_ends() {
    let source = common::corpus_case(
        include_str!("../tools/macho-diff/x86-64-programs.txt"),
        "tentative common declarations and later definitions",
    );
    let b = macho_for("x86-64", source).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let text = command64(&b, 0x19) + 72;
    assert_eq!(b[word(text + 48)], 2); // .ifdef sees an undefined symbol
    let symbols = command64(&b, 2);
    let entry = |i: usize| word(symbols + 8) + 16 * i;
    assert_eq!(word(symbols + 12), 5);
    assert_eq!(&b[entry(0) + 4..entry(0) + 6], &[0xf, 2]); // _array in __bss
    assert_eq!(&b[entry(1) + 4..entry(1) + 6], &[0xf, 3]); // _buffer in __data
    assert_eq!(word(entry(2) + 8), 42);
    assert_eq!(word(entry(3) + 8), 5);
    assert_eq!(word(entry(4) + 4), 0x0300_0001); // _reserved, 2^3 alignment
    assert_eq!(word(entry(4) + 8), 8);

    for src in [
        "_x:nop\n.comm _x,4",
        ".lcomm _x,4\n.comm _x,8",
        ".comm _x,4\n_x:nop\n.comm _x,8",
        ".comm Lprivate,4",
    ] {
        assert!(macho_for("x86-64", src).is_err(), "{src}");
    }
}

#[cfg(feature = "x86")]
#[test]
fn mach_o_indirect_aliases_name_the_final_target_in_the_string_table() {
    let source = common::corpus_case(
        include_str!("../tools/macho-diff/x86-64-programs.txt"),
        "indirect aliases and a suffix-shared target name",
    );
    let b = macho_for("x86-64", source).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let dysym = command64(&b, 0xb);
    assert_eq!(word(dysym + 12), 0); // no local entries
    assert_eq!(word(dysym + 20), 1); // one external definition
    assert_eq!(word(dysym + 28), 9); // includes local indirect aliases
    let sym = command64(&b, 2);
    let entry = |i: usize| word(sym + 8) + 16 * i;
    assert_eq!(word(entry(7)), word(entry(0)) + "_export_long".len());
    for (alias, ty, target) in [
        (1, 0xb, 7),
        (2, 0xb, 7),
        (3, 0x1b, 7),
        (5, 0xa, 6),
        (9, 0xa, 8),
    ] {
        let (a, t) = (entry(alias), entry(target));
        assert_eq!(b[a + 4], ty);
        assert_eq!(b[a + 5], 0);
        assert_eq!(&b[a + 6..a + 8], &b[t + 6..t + 8]); // weak and common flags
        assert_eq!(word(a + 8), word(t));
    }
    let data = command64(&b, 0x19) + 72 + 80;
    assert_eq!(word(data + 60), 3);
    for i in 0..3 {
        assert_eq!(word(word(data + 56) + 8 * i + 4) & 0xffffff, 7);
    }
}

#[cfg(feature = "x86")]
#[test]
fn mach_o_rejects_unrepresentable_symbol_aliases() {
    for (src, message) in [
        (".set _alias, Lmissing", "undefined assembler-local symbol"),
        (
            ".globl _alias\n_alias = _external+4",
            "cannot have an offset",
        ),
        (
            ".set _alias, _second-_first\n_first:nop\n.data\n_second:.long 0",
            "unresolved difference",
        ),
        ("_alias = _alias", "circular"),
    ] {
        let err = macho_for("x86-64", src).unwrap_err();
        assert!(err.contains(message), "{src}: {err}");
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn mach_o_folds_assigned_ranges_after_alignment_and_keeps_direct_atom_pairs() {
    let source = common::corpus_case(
        include_str!("../tools/macho-diff/arm64-programs.txt"),
        "assigned and direct distances across aligned functions",
    );
    let b = macho_for("arm64", source).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let info = command64(&b, 0x19) + 72 + 80;
    let data = word(info + 48);
    assert_eq!(word(data), 20);
    assert_eq!(word(data + 4), 10);
    assert_eq!(word(data + 8), 4); // Lafter's offset in _after
    assert_eq!(word(info + 60), 3);
    let relocs = word(info + 56);
    assert_eq!(word(relocs), 12);
    assert_eq!(word(relocs + 4) >> 24, 0x06); // one section-relative address
    assert_eq!(word(relocs + 8), 8);
    assert_eq!(word(relocs + 12) >> 24, 0x1c); // external SUBTRACTOR
    assert_eq!(word(relocs + 16), 8);
    assert_eq!(word(relocs + 20) >> 24, 0x0c); // external UNSIGNED
}

#[cfg(feature = "aarch64")]
#[test]
fn arm64_compiler_dwarf_sections_keep_their_flags_and_start_symbols() {
    let source = common::corpus_case(
        include_str!("../tools/macho-diff/arm64-programs.txt"),
        "Darwin accelerator and location sections",
    );
    let b = macho_for("arm64", source).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let segment = command64(&b, 0x19);
    let attrs = |section: usize| word(segment + 72 + section * 80 + 64);
    for i in 1..=12 {
        assert_eq!(attrs(i), 0x0200_0000); // S_ATTR_DEBUG
    }
    assert_eq!(attrs(13), 0); // A user section in __DWARF stays ordinary.
    let sym = command64(&b, 2);
    assert_eq!(word(sym + 12), 5);
    let sections: Vec<_> = (0..5).map(|i| b[word(sym + 8) + 16 * i + 5]).collect();
    // Only __text, __debug_pubnames, __debug_cu_index, __swift_ast and
    // the user-defined section have explicit ltmpN entries.
    assert_eq!(sections, [1, 11, 12, 13, 14]);
}

#[cfg(feature = "aarch64")]
#[test]
fn arm64_linker_hints_use_final_addresses_and_leave_room_for_indirect_symbols() {
    let corpus = include_str!("../tools/macho-diff/arm64-programs.txt");
    let src = common::corpus_case(
        corpus,
        "arm64 linker optimization hints in a second text section",
    );
    let b = macho_for("arm64", src).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let hint = command64(&b, 0x2e);
    let start = word(hint + 8);
    // All eight kinds and a numeric spelling, with addresses 128, 132, 136.
    // The final two zeros round LC_LINKER_OPTIMIZATION_HINT to eight bytes.
    assert_eq!(
        &b[start..start + word(hint + 12)],
        unhex(&[
            "01 02 80 01 84 01 02 02 84 01 80 01",
            "03 03 80 01 84 01 88 01 04 03 80 01 84 01 88 01",
            "05 03 80 01 84 01 88 01 06 03 80 01 84 01 88 01",
            "07 02 84 01 88 01 08 02 80 01 84 01 07 02 80 01 84 01 00 00",
        ])
    );

    let src = common::corpus_case(
        corpus,
        "linker hints with data regions and indirect symbols",
    );
    let b = macho_for("arm64", src).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let start = word(command64(&b, 0x2e) + 8);
    assert_eq!(&b[start..start + 8], &[7, 2, 0, 4, 0, 0, 0, 0]);
    assert_eq!(word(command64(&b, 0x29) + 8) + 8, start);
    assert_eq!(word(command64(&b, 0xb) + 56), start + 8);
    assert_eq!(word(command64(&b, 2) + 8), start + 12);
}

#[cfg(feature = "aarch64")]
#[test]
fn arm64_linker_hints_require_a_known_kind_and_defined_operands() {
    for args in [
        "",
        "0 L0,L1",
        "9 L0,L1",
        "adrpadd L0,L1",
        "3 L0,L1",
        "7 L0,L1,L0",
        "AdrpLdr L0 L1",
        "AdrpAdrp L0, L1+4",
        "AdrpAdd L0,missing",
    ] {
        let src = format!("L0: nop\nL1: nop\n.loh {args}\n");
        assert!(macho_for("arm64", &src).is_err(), "{src}");
    }
}

/// A C `main` calling `printf`, with Darwin's `;` comments.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_hello_as_clang_writes_it() {
    let src = r#"	.section	__TEXT,__text,regular,pure_instructions
	.build_version macos, 14, 0	sdk_version 14, 4
	.globl	_main                           ; -- Begin function main
	.p2align	2
_main:                                  ; @main
	stp	x29, x30, [sp, #-16]!
	mov	x29, sp
	adrp	x0, l_.str@PAGE
	add	x0, x0, l_.str@PAGEOFF
	bl	_printf
	mov	w0, #0
	ldp	x29, x30, [sp], #16
	ret
	.section	__TEXT,__cstring,cstring_literals
l_.str:                                 ; @.str
	.asciz	"Hello, %s!\n"
.subsections_via_symbols
"#;
    assert_object(
        "aarch64",
        src,
        &[
            "cf fa ed fe 0c 00 00 01 00 00 00 00 01 00 00 00",
            "04 00 00 00 68 01 00 00 00 20 00 00 00 00 00 00",
            "19 00 00 00 e8 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "2c 00 00 00 00 00 00 00 88 01 00 00 00 00 00 00",
            "2c 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "02 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "20 00 00 00 00 00 00 00 88 01 00 00 02 00 00 00",
            "b8 01 00 00 03 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 63 73 74 72 69 6e",
            "67 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 20 00 00 00 00 00 00 00",
            "0c 00 00 00 00 00 00 00 a8 01 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 32 00 00 00 18 00 00 00",
            "01 00 00 00 00 00 0e 00 00 04 0e 00 00 00 00 00",
            "02 00 00 00 18 00 00 00 d0 01 00 00 05 00 00 00",
            "20 02 00 00 28 00 00 00 0b 00 00 00 50 00 00 00",
            "00 00 00 00 03 00 00 00 03 00 00 00 01 00 00 00",
            "04 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 fd 7b bf a9 fd 03 00 91",
            "00 00 00 90 00 00 00 91 00 00 00 94 00 00 80 52",
            "fd 7b c1 a8 c0 03 5f d6 48 65 6c 6c 6f 2c 20 25",
            "73 21 0a 00 00 00 00 00 10 00 00 00 04 00 00 2d",
            "0c 00 00 00 01 00 00 4c 08 00 00 00 01 00 00 3d",
            "1c 00 00 00 0e 01 00 00 00 00 00 00 00 00 00 00",
            "01 00 00 00 0e 02 00 00 20 00 00 00 00 00 00 00",
            "16 00 00 00 0e 02 00 00 20 00 00 00 00 00 00 00",
            "08 00 00 00 0f 01 00 00 00 00 00 00 00 00 00 00",
            "0e 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00",
            "00 6c 5f 2e 73 74 72 00 5f 6d 61 69 6e 00 5f 70",
            "72 69 6e 74 66 00 6c 74 6d 70 31 00 6c 74 6d 70",
            "30 00 00 00 00 00 00 00",
        ],
    );
}

/// Page references with and without addends, loads through the GOT, and pairs.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_pages_the_got_and_addends() {
    let src = r#"	.text
	.p2align	2
_f:
	bl	_ext
	bl	_ext+8
	adrp	x0, (_ext+16)@PAGE
	add	x0, x0, (_ext+16)@PAGEOFF
	adrp	x1, Lnear@PAGE
	ldr	x1, [x1, Lnear@PAGEOFF]
	adrp	x2, _ext@GOTPAGE
	ldr	x2, [x2, _ext@GOTPAGEOFF]
	adrp	x3, Ls@PAGE
	add	x3, x3, Ls@PAGEOFF
_g:
	ret
Lnear:
	ret
	.cstring
Ls:
	.asciz	"s"
	.data
_d:
	.quad	_ext
	.quad	_g+4
	.long	_g - Ldata
	.long	_personality@GOT - .
	.quad	_personality@GOT
Ldata:
	.long	0
	.subsections_via_symbols
"#;
    assert_object(
        "aarch64",
        src,
        &[
            "cf fa ed fe 0c 00 00 01 00 00 00 00 01 00 00 00",
            "03 00 00 00 a0 01 00 00 00 20 00 00 00 00 00 00",
            "19 00 00 00 38 01 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "56 00 00 00 00 00 00 00 c0 01 00 00 00 00 00 00",
            "56 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "03 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "30 00 00 00 00 00 00 00 c0 01 00 00 02 00 00 00",
            "18 02 00 00 0f 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 63 73 74 72 69 6e",
            "67 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 30 00 00 00 00 00 00 00",
            "02 00 00 00 00 00 00 00 f0 01 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 64 61 74 61 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 32 00 00 00 00 00 00 00",
            "24 00 00 00 00 00 00 00 f2 01 00 00 00 00 00 00",
            "90 02 00 00 06 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 18 00 00 00",
            "c0 02 00 00 09 00 00 00 50 03 00 00 38 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 07 00 00 00",
            "07 00 00 00 00 00 00 00 07 00 00 00 02 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 94 00 00 00 94 00 00 00 90 00 00 00 91",
            "01 00 00 90 21 00 40 f9 02 00 00 90 42 00 40 f9",
            "03 00 00 90 63 00 00 91 c0 03 5f d6 c0 03 5f d6",
            "73 00 00 00 00 00 00 00 00 00 04 00 00 00 00 00",
            "00 00 e0 ff ff ff ec ff ff ff 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 24 00 00 00 02 00 00 4c",
            "20 00 00 00 02 00 00 3d 1c 00 00 00 07 00 00 6c",
            "18 00 00 00 07 00 00 5d 14 00 00 00 04 00 00 a4",
            "14 00 00 00 03 00 00 4c 10 00 00 00 04 00 00 a4",
            "10 00 00 00 03 00 00 3d 0c 00 00 00 10 00 00 a4",
            "0c 00 00 00 07 00 00 4c 08 00 00 00 10 00 00 a4",
            "08 00 00 00 07 00 00 3d 04 00 00 00 08 00 00 a4",
            "04 00 00 00 07 00 00 2d 00 00 00 00 07 00 00 2d",
            "18 00 00 00 08 00 00 7e 14 00 00 00 08 00 00 7d",
            "10 00 00 00 06 00 00 1c 10 00 00 00 03 00 00 0c",
            "08 00 00 00 03 00 00 0e 00 00 00 00 07 00 00 0e",
            "2b 00 00 00 0e 01 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 0e 01 00 00 00 00 00 00 00 00 00 00",
            "13 00 00 00 0e 02 00 00 30 00 00 00 00 00 00 00",
            "16 00 00 00 0e 01 00 00 28 00 00 00 00 00 00 00",
            "25 00 00 00 0e 02 00 00 30 00 00 00 00 00 00 00",
            "1f 00 00 00 0e 03 00 00 32 00 00 00 00 00 00 00",
            "1c 00 00 00 0e 03 00 00 32 00 00 00 00 00 00 00",
            "0e 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00",
            "01 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00",
            "00 5f 70 65 72 73 6f 6e 61 6c 69 74 79 00 5f 65",
            "78 74 00 4c 73 00 5f 67 00 5f 66 00 5f 64 00 6c",
            "74 6d 70 32 00 6c 74 6d 70 31 00 6c 74 6d 70 30",
            "00 00 00 00 00 00 00 00",
        ],
    );
}

/// Which branches within a section llvm-mc resolves when the file does not ask for real atoms.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_branches_within_a_section() {
    let src = r#"	.text
	.p2align	2
_f:
	bl	_g
	b	Lnear
	b.eq	Lnear
	cbz	x0, Lnear
	adr	x2, Lnear
	ldr	x3, Lpool
Lnear:
	bl	_f
	ret
_g:
	b	_f
Lpool:
	.quad	0x1122334455667788
"#;
    assert_object(
        "aarch64",
        src,
        &[
            "cf fa ed fe 0c 00 00 01 00 00 00 00 01 00 00 00",
            "03 00 00 00 00 01 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 98 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "2c 00 00 00 00 00 00 00 20 01 00 00 00 00 00 00",
            "2c 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "01 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "2c 00 00 00 00 00 00 00 20 01 00 00 02 00 00 00",
            "00 00 00 00 00 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 18 00 00 00",
            "50 01 00 00 03 00 00 00 80 01 00 00 10 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 03 00 00 00",
            "03 00 00 00 00 00 00 00 03 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "08 00 00 94 05 00 00 14 80 00 00 54 60 00 00 b4",
            "42 00 00 10 83 00 00 58 fa ff ff 97 c0 03 5f d6",
            "f8 ff ff 17 88 77 66 55 44 33 22 11 00 00 00 00",
            "07 00 00 00 0e 01 00 00 00 00 00 00 00 00 00 00",
            "04 00 00 00 0e 01 00 00 00 00 00 00 00 00 00 00",
            "01 00 00 00 0e 01 00 00 20 00 00 00 00 00 00 00",
            "00 5f 67 00 5f 66 00 6c 74 6d 70 30 00 00 00 00",
        ],
    );
}

/// llvm-mc refuses this too.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_adr_to_another_object_is_refused() {
    let err = macho_for("aarch64", "\tadr x0, _ext\n").expect_err("should be refused");
    assert!(err.contains("no Mach-O relocation"), "{err}");
}

/// llvm-mc refuses this too.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_page_references_need_the_darwin_spelling() {
    let err = macho_for("aarch64", "\tadrp x0, _ext\n").expect_err("should be refused");
    assert!(err.contains("@PAGE"), "{err}");
}

/// llvm-mc refuses this too ("unknown AArch64 fixup kind"): the move-wide
/// groups are an ELF spelling, and Mach-O has no relocation for one.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_move_wide_groups_are_refused() {
    let err = macho_for("aarch64", "\tmovz x0, :abs_g0_nc:_ext\n").expect_err("should be refused");
    assert!(err.contains("16-bit group of an address"), "{err}");
}

#[cfg(feature = "aarch64")]
#[test]
fn arm64_pc_relative_got_references_keep_relocations_and_section_offsets() {
    let source = common::corpus_case(
        include_str!("../tools/macho-diff/arm64-programs.txt"),
        "PC-relative GOT references in code and exception tables",
    );
    let b = macho_for("arm64", source).unwrap();
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let text = command64(&b, 0x19) + 72;
    let table = text + 80;
    assert_eq!(word(text + 60), 2);
    assert_eq!(word(table + 60), 4);
    for site in [word(text + 56), word(text + 56) + 8] {
        assert_eq!(word(site + 4) >> 24, 0x7d); // PC-relative ARM64_RELOC_POINTER_TO_GOT
    }
    let field = |header, offset| word(word(header + 48) + offset) as i32;
    assert_eq!(field(text, 20), -4);
    assert_eq!(field(text, 24), -8);
    assert_eq!(field(table, 4), 12);
    assert_eq!(field(table, 8), 16);
    assert_eq!(field(table, 12), -12);
    assert_eq!(field(table, 16), 0);
    for op in ["PAGEOFF", "GOT@GOT", "bad"] {
        let src = format!("_value: ret\n.long _value@{op} - .\n");
        assert!(macho_for("arm64", &src).is_err(), "{src}");
    }
}

/// llvm-mc refuses this too.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_got_references_take_no_addend() {
    let err = macho_for("aarch64", "\tadrp x0, (_ext+8)@GOTPAGE\n").expect_err("should be refused");
    assert!(err.contains("cannot have an addend"), "{err}");
}

/// llvm-mc refuses this too.
#[cfg(feature = "x86")]
#[test]
fn x86_64_absolute_32_bit_addresses_are_refused() {
    let err = macho_for("x86-64", "\tmovq $_ext, %rax\n").expect_err("should be refused");
    assert!(err.contains("32-bit absolute address"), "{err}");
}

/// llvm-mc refuses this too.
#[cfg(feature = "x86")]
#[test]
fn x86_64_differences_name_defined_symbols() {
    let err = macho_for("x86-64", "\t.long _ext - _f\n_f: ret\n").expect_err("should be refused");
    assert!(err.contains("only subtract symbols defined"), "{err}");
}

/// A line table and a frame table in the sections Darwin puts them in,
/// with the relocations llvm-mc leaves behind: one against `__text` for
/// the line program's address, and none at all in `__TEXT,__eh_frame`,
/// whose FDE address llvm-mc works out itself.
#[cfg(feature = "x86")]
#[test]
fn x86_64_debug_and_frame_sections() {
    let src = r#"	.section	__TEXT,__text,regular,pure_instructions
	.file	1 "a.c"
	.globl	_f
_f:
	.cfi_startproc
	.loc	1 3 0
	pushq	%rbp
	.cfi_def_cfa_offset 16
	.cfi_offset %rbp, -16
	movq	%rsp, %rbp
	.cfi_def_cfa_register %rbp
	.loc	1 4 0
	popq	%rbp
	retq
	.cfi_endproc
"#;
    assert_object(
        "x86-64",
        src,
        &[
            "cf fa ed fe 07 00 00 01 03 00 00 00 01 00 00 00",
            "03 00 00 00 a0 01 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 38 01 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "7f 00 00 00 00 00 00 00 c0 01 00 00 00 00 00 00",
            "7f 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "03 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "06 00 00 00 00 00 00 00 c0 01 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 65 68 5f 66 72 61",
            "6d 65 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 08 00 00 00 00 00 00 00",
            "40 00 00 00 00 00 00 00 c8 01 00 00 03 00 00 00",
            "00 00 00 00 00 00 00 00 0b 00 00 68 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 64 65 62 75 67 5f",
            "6c 69 6e 65 00 00 00 00 5f 5f 44 57 41 52 46 00",
            "00 00 00 00 00 00 00 00 48 00 00 00 00 00 00 00",
            "37 00 00 00 00 00 00 00 08 02 00 00 00 00 00 00",
            "40 02 00 00 01 00 00 00 00 00 00 02 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 18 00 00 00",
            "48 02 00 00 01 00 00 00 58 02 00 00 08 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 01 00 00 00 01 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "55 48 89 e5 5d c3 00 00 14 00 00 00 00 00 00 00",
            "01 7a 52 00 01 78 10 01 10 0c 07 08 90 01 00 00",
            "24 00 00 00 1c 00 00 00 d8 ff ff ff ff ff ff ff",
            "06 00 00 00 00 00 00 00 00 41 0e 10 86 02 43 0d",
            "06 00 00 00 00 00 00 00 33 00 00 00 04 00 1b 00",
            "00 00 01 01 01 fb 0e 0d 00 01 01 01 01 00 00 00",
            "01 00 00 01 00 61 2e 63 00 00 00 00 00 00 09 02",
            "00 00 00 00 00 00 00 00 14 4b 02 02 00 01 01 00",
            "28 00 00 00 01 00 00 06 01 00 00 00 0f 01 00 00",
            "00 00 00 00 00 00 00 00 00 5f 66 00 00 00 00 00",
        ],
    );
}

/// A standard frame pointer prologue on arm64, which the compact unwind word
/// `UNWIND_ARM64_MODE_FRAME` describes on its own: `__LD,__compact_unwind`
/// alone, with no frame table beside it, and the one relocation naming the
/// section the function is in, as a compact unwind entry's does.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_compact_unwind_describes_a_frame() {
    let src = r#"	.section	__TEXT,__text,regular,pure_instructions
	.globl	_f
_f:
	.cfi_startproc
	stp	x29, x30, [sp, #-16]!
	.cfi_def_cfa_offset 16
	mov	x29, sp
	.cfi_def_cfa w29, 16
	.cfi_offset w30, -8
	.cfi_offset w29, -16
	ldp	x29, x30, [sp], #16
	ret
	.cfi_endproc
"#;
    assert_object(
        "aarch64",
        src,
        &[
            "cf fa ed fe 0c 00 00 01 00 00 00 00 01 00 00 00",
            "03 00 00 00 50 01 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 e8 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "30 00 00 00 00 00 00 00 70 01 00 00 00 00 00 00",
            "30 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "02 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "10 00 00 00 00 00 00 00 70 01 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 63 6f 6d 70 61 63",
            "74 5f 75 6e 77 69 6e 64 5f 5f 4c 44 00 00 00 00",
            "00 00 00 00 00 00 00 00 10 00 00 00 00 00 00 00",
            "20 00 00 00 00 00 00 00 80 01 00 00 03 00 00 00",
            "a0 01 00 00 01 00 00 00 00 00 00 02 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 18 00 00 00",
            "a8 01 00 00 03 00 00 00 d8 01 00 00 10 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 02 00 00 00",
            "02 00 00 00 01 00 00 00 03 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "fd 7b bf a9 fd 03 00 91 fd 7b c1 a8 c0 03 5f d6",
            "00 00 00 00 00 00 00 00 10 00 00 00 00 00 00 04",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 01 00 00 06 0a 00 00 00 0e 01 00 00",
            "00 00 00 00 00 00 00 00 04 00 00 00 0e 02 00 00",
            "10 00 00 00 00 00 00 00 01 00 00 00 0f 01 00 00",
            "00 00 00 00 00 00 00 00 00 5f 66 00 6c 74 6d 70",
            "31 00 6c 74 6d 70 30 00",
        ],
    );
}

/// A thread-local variable on arm64: the descriptor in `__DATA,__thread_vars`
/// pointing at its initial value in `__DATA,__thread_data`, and the pair of
/// relocations the code reaches the descriptor through.
#[cfg(feature = "aarch64")]
#[test]
fn arm64_thread_local_variable() {
    let src = r#"	.section	__DATA,__thread_data,thread_local_regular
	.p2align	3
_v$tlv$init:
	.quad	42
	.section	__DATA,__thread_vars,thread_local_variables
	.globl	_v
_v:
	.quad	__tlv_bootstrap
	.quad	0
	.quad	_v$tlv$init
	.section	__TEXT,__text,regular,pure_instructions
	.globl	_f
_f:
	adrp	x0, _v@TLVPPAGE
	ldr	x0, [x0, _v@TLVPPAGEOFF]
	ldr	x1, [x0]
	blr	x1
	ret
"#;
    assert_object(
        "aarch64",
        src,
        &[
            "cf fa ed fe 0c 00 00 01 00 00 00 00 01 00 00 00",
            "03 00 00 00 a0 01 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 38 01 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "38 00 00 00 00 00 00 00 c0 01 00 00 00 00 00 00",
            "38 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "03 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "14 00 00 00 00 00 00 00 c0 01 00 00 00 00 00 00",
            "f8 01 00 00 02 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 74 68 72 65 61 64",
            "5f 64 61 74 61 00 00 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 18 00 00 00 00 00 00 00",
            "08 00 00 00 00 00 00 00 d8 01 00 00 03 00 00 00",
            "00 00 00 00 00 00 00 00 11 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 74 68 72 65 61 64",
            "5f 76 61 72 73 00 00 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 20 00 00 00 00 00 00 00",
            "18 00 00 00 00 00 00 00 e0 01 00 00 00 00 00 00",
            "08 02 00 00 02 00 00 00 13 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 02 00 00 00 18 00 00 00",
            "18 02 00 00 07 00 00 00 88 02 00 00 38 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 04 00 00 00",
            "04 00 00 00 02 00 00 00 06 00 00 00 01 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 90 00 00 40 f9 01 00 40 f9 20 00 3f d6",
            "c0 03 5f d6 00 00 00 00 2a 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 04 00 00 00 05 00 00 9c",
            "00 00 00 00 05 00 00 8d 10 00 00 00 02 00 00 0e",
            "00 00 00 00 06 00 00 0e 2f 00 00 00 0e 01 00 00",
            "00 00 00 00 00 00 00 00 29 00 00 00 0e 02 00 00",
            "18 00 00 00 00 00 00 00 04 00 00 00 0e 02 00 00",
            "18 00 00 00 00 00 00 00 23 00 00 00 0e 03 00 00",
            "20 00 00 00 00 00 00 00 20 00 00 00 0f 01 00 00",
            "00 00 00 00 00 00 00 00 01 00 00 00 0f 03 00 00",
            "20 00 00 00 00 00 00 00 10 00 00 00 01 00 00 00",
            "00 00 00 00 00 00 00 00 00 5f 76 00 5f 76 24 74",
            "6c 76 24 69 6e 69 74 00 5f 5f 74 6c 76 5f 62 6f",
            "6f 74 73 74 72 61 70 00 5f 66 00 6c 74 6d 70 32",
            "00 6c 74 6d 70 31 00 6c 74 6d 70 30 00 00 00 00",
        ],
    );
}

/// Apple's mach-o/loader.h, dysymtab_command. Pointer sections index a
/// contiguous run of 32-bit symbol indices via section_64.reserved1.
/// Check the references directly because llvm-mc 22 misplaces the last one.
#[cfg(feature = "x86")]
#[test]
fn indirect_symbols_are_contiguous_per_section() {
    let b = macho_for(
        "x86-64",
        concat!(
            ".non_lazy_symbol_pointer\n.indirect_symbol _a\n.quad 0\n",
            ".section __DATA,__other,non_lazy_symbol_pointers\n.indirect_symbol _b\n.quad 0\n",
            ".non_lazy_symbol_pointer\n.indirect_symbol _c\n.quad 0\n",
        ),
    )
    .unwrap();

    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let segment = command64(&b, 0x19); // LC_SEGMENT_64
    let sym = command64(&b, 2); // LC_SYMTAB
    let dysym = command64(&b, 0xb); // LC_DYSYMTAB
    assert_eq!(word(dysym + 60), 3);
    let pointers = |section: &str| {
        let h = (0..word(segment + 64))
            .map(|i| segment + 72 + i * 80)
            .find(|&at| b[at..at + 16].starts_with(section.as_bytes()))
            .unwrap();
        let count = u64::from_le_bytes(b[h + 40..h + 48].try_into().unwrap()) as usize / 8;
        let base = word(h + 68);
        (base..base + count)
            .map(|slot| {
                let index = word(word(dysym + 56) + slot * 4);
                let name = word(sym + 16) + word(word(sym + 8) + index * 16);
                std::ffi::CStr::from_bytes_until_nul(&b[name..])
                    .unwrap()
                    .to_str()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(pointers("__nl_symbol_ptr"), ["_a", "_c"]);
    assert_eq!(pointers("__other"), ["_b"]);
}

/// `.indirect_symbol` in a non-lazy and in a lazy pointer section, with the
/// deployment target and a linker option beside them: the indirect symbol
/// table the `LC_DYSYMTAB` points at, the lazy reference type on the symbol
/// only the lazy pointer named, and the `LC_LINKER_OPTION` that comes after
/// the symbol table's commands.
#[cfg(feature = "x86")]
#[test]
fn x86_64_indirect_symbols_and_load_commands() {
    let src = r#"	.macosx_version_min 10, 15, 4
	.linker_option "-lSystem"
	.section	__DATA,__nl_symbol_ptr,non_lazy_symbol_pointers
	.p2align	3
	.indirect_symbol _ext
L_ext$non_lazy_ptr:
	.quad	0
	.section	__DATA,__la_symbol_ptr,lazy_symbol_pointers
	.p2align	3
	.indirect_symbol _lazy
L_lazy$lazy_ptr:
	.quad	0
"#;
    assert_object(
        "x86-64",
        src,
        &[
            "cf fa ed fe 07 00 00 01 03 00 00 00 01 00 00 00",
            "05 00 00 00 c8 01 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 38 01 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "10 00 00 00 00 00 00 00 e8 01 00 00 00 00 00 00",
            "10 00 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "03 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 e8 01 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 6e 6c 5f 73 79 6d",
            "62 6f 6c 5f 70 74 72 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "08 00 00 00 00 00 00 00 e8 01 00 00 03 00 00 00",
            "00 00 00 00 00 00 00 00 06 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 6c 61 5f 73 79 6d",
            "62 6f 6c 5f 70 74 72 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 08 00 00 00 00 00 00 00",
            "08 00 00 00 00 00 00 00 f0 01 00 00 03 00 00 00",
            "00 00 00 00 00 00 00 00 07 00 00 00 01 00 00 00",
            "00 00 00 00 00 00 00 00 24 00 00 00 10 00 00 00",
            "04 0f 0a 00 00 00 00 00 02 00 00 00 18 00 00 00",
            "00 02 00 00 02 00 00 00 20 02 00 00 10 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 02 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 f8 01 00 00 02 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "2d 00 00 00 18 00 00 00 01 00 00 00 2d 6c 53 79",
            "73 74 65 6d 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 01 00 00 00",
            "07 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00",
            "01 00 00 00 01 00 01 00 00 00 00 00 00 00 00 00",
            "00 5f 6c 61 7a 79 00 5f 65 78 74 00 00 00 00 00",
        ],
    );
}

/// Every shape a 32-bit relocation takes: the ordinary record naming a
/// section or a symbol, the scattered one carrying an address, and the
/// `SECTDIFF` and `PAIR` a difference of symbols needs.
#[cfg(feature = "x86")]
#[test]
fn i386_relocation_kinds() {
    let src = r#"	.text
	.globl	_f
_f:
	calll	_u
	calll	_g
	movl	_d, %eax
	retl
	.section	__TEXT,__other
	.globl	_g
_g:
	nop
	.data
_d:
	.long	1
_e:
	.long	_d
	.long	_d+4
	.long	_u
	.long	_u+4
	.long	_e-_d
	.long	_f-_d
"#;
    assert_object(
        "i386",
        src,
        &[
            "ce fa ed fe 07 00 00 00 03 00 00 00 01 00 00 00",
            "03 00 00 00 6c 01 00 00 00 00 00 00 01 00 00 00",
            "04 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 2d 00 00 00 88 01 00 00",
            "2d 00 00 00 07 00 00 00 07 00 00 00 03 00 00 00",
            "00 00 00 00 5f 5f 74 65 78 74 00 00 00 00 00 00",
            "00 00 00 00 5f 5f 54 45 58 54 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 10 00 00 00 88 01 00 00",
            "00 00 00 00 b8 01 00 00 03 00 00 00 00 04 00 80",
            "00 00 00 00 00 00 00 00 5f 5f 6f 74 68 65 72 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 10 00 00 00 01 00 00 00",
            "98 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 04 00 00 00 00 00 00 00 00 00 00 5f 5f 64 61",
            "74 61 00 00 00 00 00 00 00 00 00 00 5f 5f 44 41",
            "54 41 00 00 00 00 00 00 00 00 00 00 11 00 00 00",
            "1c 00 00 00 99 01 00 00 00 00 00 00 d0 01 00 00",
            "06 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "02 00 00 00 18 00 00 00 00 02 00 00 05 00 00 00",
            "3c 02 00 00 10 00 00 00 0b 00 00 00 50 00 00 00",
            "00 00 00 00 02 00 00 00 02 00 00 00 02 00 00 00",
            "04 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 e8 fb ff ff ff e8 06 00",
            "00 00 a1 11 00 00 00 c3 90 01 00 00 00 11 00 00",
            "00 15 00 00 00 00 00 00 00 04 00 00 00 04 00 00",
            "00 ef ff ff ff 00 00 00 0b 00 00 00 03 00 00 04",
            "06 00 00 00 02 00 00 05 01 00 00 00 04 00 00 0d",
            "18 00 00 a2 00 00 00 00 00 00 00 a1 11 00 00 00",
            "10 00 00 00 04 00 00 0c 0c 00 00 00 04 00 00 0c",
            "08 00 00 a0 11 00 00 00 04 00 00 00 03 00 00 04",
            "0d 00 00 00 0e 03 00 00 11 00 00 00 0a 00 00 00",
            "0e 03 00 00 15 00 00 00 07 00 00 00 0f 01 00 00",
            "00 00 00 00 04 00 00 00 0f 02 00 00 10 00 00 00",
            "01 00 00 00 01 00 00 00 00 00 00 00 00 5f 75 00",
            "5f 67 00 5f 66 00 5f 65 00 5f 64 00",
        ],
    );
}

/// A C `main` calling `printf` through the PIC base, as clang writes it
/// for a 32-bit target.
#[cfg(feature = "x86")]
#[test]
fn i386_hello_as_clang_writes_it() {
    let src = r#"	.section	__TEXT,__text,regular,pure_instructions
	.globl	_main
	.align	4, 0x90
_main:
	pushl	%ebp
	movl	%esp, %ebp
	subl	$8, %esp
	calll	L0$pb
L0$pb:
	popl	%eax
	leal	L_.str-L0$pb(%eax), %eax
	movl	%eax, (%esp)
	calll	_printf
	xorl	%eax, %eax
	addl	$8, %esp
	popl	%ebp
	retl
	.section	__TEXT,__cstring,cstring_literals
L_.str:
	.asciz	"Hello from rsasm!\n"
.subsections_via_symbols
"#;
    assert_object(
        "i386",
        src,
        &[
            "ce fa ed fe 07 00 00 00 03 00 00 00 01 00 00 00",
            "03 00 00 00 28 01 00 00 00 20 00 00 01 00 00 00",
            "c0 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 34 00 00 00 44 01 00 00",
            "34 00 00 00 07 00 00 00 07 00 00 00 02 00 00 00",
            "00 00 00 00 5f 5f 74 65 78 74 00 00 00 00 00 00",
            "00 00 00 00 5f 5f 54 45 58 54 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 21 00 00 00 44 01 00 00",
            "04 00 00 00 78 01 00 00 03 00 00 00 00 04 00 80",
            "00 00 00 00 00 00 00 00 5f 5f 63 73 74 72 69 6e",
            "67 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 21 00 00 00 13 00 00 00",
            "65 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "02 00 00 00 00 00 00 00 00 00 00 00 02 00 00 00",
            "18 00 00 00 90 01 00 00 02 00 00 00 a8 01 00 00",
            "10 00 00 00 0b 00 00 00 50 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 01 00 00 00 01 00 00 00",
            "01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 55 89 e5 83 ec 08 e8 00 00 00 00 58",
            "8d 80 16 00 00 00 89 04 24 e8 e6 ff ff ff 31 c0",
            "83 c4 08 5d c3 48 65 6c 6c 6f 20 66 72 6f 6d 20",
            "72 73 61 73 6d 21 0a 00 16 00 00 00 01 00 00 0d",
            "0e 00 00 a4 21 00 00 00 00 00 00 a1 0b 00 00 00",
            "01 00 00 00 0f 01 00 00 00 00 00 00 07 00 00 00",
            "01 00 00 00 00 00 00 00 00 5f 6d 61 69 6e 00 5f",
            "70 72 69 6e 74 66 00 00",
        ],
    );
}

/// A thread-local variable's descriptor, reached both directly and through
/// the PIC base.
#[cfg(feature = "x86")]
#[test]
fn i386_thread_local_variable() {
    let src = r#"	.section	__DATA,__thread_data,thread_local_regular
_v$tlv$init:
	.long	42
	.section	__DATA,__thread_vars,thread_local_variables
	.globl	_v
_v:
	.long	__tlv_bootstrap
	.long	0
	.long	_v$tlv$init
	.text
	.globl	_f
_f:
	movl	_v@TLVP, %eax
	calll	*(%eax)
	calll	L0$pb
L0$pb:
	popl	%eax
	movl	_v@TLVP-L0$pb(%eax), %ecx
	retl
"#;
    assert_object(
        "i386",
        src,
        &[
            "ce fa ed fe 07 00 00 00 03 00 00 00 01 00 00 00",
            "03 00 00 00 6c 01 00 00 00 00 00 00 01 00 00 00",
            "04 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 24 00 00 00 88 01 00 00",
            "24 00 00 00 07 00 00 00 07 00 00 00 03 00 00 00",
            "00 00 00 00 5f 5f 74 65 78 74 00 00 00 00 00 00",
            "00 00 00 00 5f 5f 54 45 58 54 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 14 00 00 00 88 01 00 00",
            "00 00 00 00 ac 01 00 00 02 00 00 00 00 04 00 80",
            "00 00 00 00 00 00 00 00 5f 5f 74 68 72 65 61 64",
            "5f 64 61 74 61 00 00 00 5f 5f 44 41 54 41 00 00",
            "00 00 00 00 00 00 00 00 14 00 00 00 04 00 00 00",
            "9c 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "11 00 00 00 00 00 00 00 00 00 00 00 5f 5f 74 68",
            "72 65 61 64 5f 76 61 72 73 00 00 00 5f 5f 44 41",
            "54 41 00 00 00 00 00 00 00 00 00 00 18 00 00 00",
            "0c 00 00 00 a0 01 00 00 00 00 00 00 bc 01 00 00",
            "02 00 00 00 13 00 00 00 00 00 00 00 00 00 00 00",
            "02 00 00 00 18 00 00 00 cc 01 00 00 04 00 00 00",
            "fc 01 00 00 24 00 00 00 0b 00 00 00 50 00 00 00",
            "00 00 00 00 01 00 00 00 01 00 00 00 02 00 00 00",
            "03 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 a1 00 00 00 00 ff 10 e8",
            "00 00 00 00 58 8b 88 07 00 00 00 c3 2a 00 00 00",
            "00 00 00 00 00 00 00 00 14 00 00 00 0f 00 00 00",
            "02 00 00 5d 01 00 00 00 02 00 00 5c 08 00 00 00",
            "02 00 00 04 00 00 00 00 03 00 00 0c 04 00 00 00",
            "0e 02 00 00 14 00 00 00 20 00 00 00 0f 01 00 00",
            "00 00 00 00 01 00 00 00 0f 03 00 00 18 00 00 00",
            "10 00 00 00 01 00 00 00 00 00 00 00 00 5f 76 00",
            "5f 76 24 74 6c 76 24 69 6e 69 74 00 5f 5f 74 6c",
            "76 5f 62 6f 6f 74 73 74 72 61 70 00 5f 66 00 00",
        ],
    );
}

/// A line table and a frame table in a 32-bit object: four-byte addresses,
/// relocations naming a section apiece, and Darwin's own i386 register
/// numbering in the frame table.
#[cfg(feature = "x86")]
#[test]
fn i386_debug_and_frame_sections() {
    let src = r#"	.file	1 "a.c"
	.text
	.globl	_f
_f:
	.cfi_startproc
	.loc	1 1 0
	pushl	%ebp
	.cfi_def_cfa_offset 8
	.cfi_offset %ebp, -8
	movl	%esp, %ebp
	.cfi_def_cfa_register %ebp
	.loc	1 2 0
	popl	%ebp
	retl
	.cfi_endproc
"#;
    assert_object(
        "i386",
        src,
        &[
            "ce fa ed fe 07 00 00 00 03 00 00 00 01 00 00 00",
            "03 00 00 00 6c 01 00 00 00 00 00 00 01 00 00 00",
            "04 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 6f 00 00 00 88 01 00 00",
            "6f 00 00 00 07 00 00 00 07 00 00 00 03 00 00 00",
            "00 00 00 00 5f 5f 74 65 78 74 00 00 00 00 00 00",
            "00 00 00 00 5f 5f 54 45 58 54 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 05 00 00 00 88 01 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 04 00 80",
            "00 00 00 00 00 00 00 00 5f 5f 65 68 5f 66 72 61",
            "6d 65 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 08 00 00 00 34 00 00 00",
            "90 01 00 00 02 00 00 00 00 00 00 00 00 00 00 00",
            "0b 00 00 68 00 00 00 00 00 00 00 00 5f 5f 64 65",
            "62 75 67 5f 6c 69 6e 65 00 00 00 00 5f 5f 44 57",
            "41 52 46 00 00 00 00 00 00 00 00 00 3c 00 00 00",
            "33 00 00 00 c4 01 00 00 00 00 00 00 f8 01 00 00",
            "01 00 00 00 00 00 00 02 00 00 00 00 00 00 00 00",
            "02 00 00 00 18 00 00 00 00 02 00 00 01 00 00 00",
            "0c 02 00 00 04 00 00 00 0b 00 00 00 50 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 01 00 00 00",
            "01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 55 89 e5 5d c3 00 00 00",
            "14 00 00 00 00 00 00 00 01 7a 52 00 01 7c 08 01",
            "10 0c 05 04 88 01 00 00 18 00 00 00 1c 00 00 00",
            "d8 ff ff ff 05 00 00 00 00 41 0e 08 84 02 42 0d",
            "04 00 00 00 2f 00 00 00 04 00 1b 00 00 00 01 01",
            "01 fb 0e 0d 00 01 01 01 01 00 00 00 01 00 00 01",
            "00 61 2e 63 00 00 00 00 00 00 05 02 00 00 00 00",
            "01 3d 02 02 00 01 01 00 28 00 00 00 01 00 00 04",
            "01 00 00 00 0f 01 00 00 00 00 00 00 00 5f 66 00",
        ],
    );
}

/// The compact unwind table a macOS 10.6 deployment target asks for: a
/// frame pointer prologue, a frameless function whose saved registers the
/// word permutes, and one no word can describe.
#[cfg(feature = "x86")]
#[test]
fn x86_64_compact_unwind_describes_a_frame() {
    let src = r#"	.section	__TEXT,__text,regular,pure_instructions
	.globl	_f
_f:
	.cfi_startproc
	pushq	%rbp
	.cfi_def_cfa_offset 16
	.cfi_offset %rbp, -16
	movq	%rsp, %rbp
	.cfi_def_cfa_register %rbp
	pushq	%rbx
	.cfi_offset %rbx, -24
	popq	%rbx
	popq	%rbp
	retq
	.cfi_endproc
	.globl	_g
_g:
	.cfi_startproc
	pushq	%r12
	.cfi_def_cfa_offset 16
	.cfi_offset %r12, -16
	pushq	%rbx
	.cfi_offset %rbx, -24
	pushq	%r14
	.cfi_offset %r14, -32
	retq
	.cfi_endproc
	.globl	_h
_h:
	.cfi_startproc
	.cfi_def_cfa_offset 16
	.cfi_escape 0x08
	retq
	.cfi_endproc
	.globl	_k
_k:
	.cfi_startproc
	nop
	.cfi_endproc
"#;
    assert_object_for(
        "x86-64",
        "x86_64-apple-macos10.6",
        src,
        &[
            "cf fa ed fe 07 00 00 01 03 00 00 00 01 00 00 00",
            "04 00 00 00 b0 01 00 00 00 00 00 00 00 00 00 00",
            "19 00 00 00 38 01 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "18 01 00 00 00 00 00 00 d0 01 00 00 00 00 00 00",
            "18 01 00 00 00 00 00 00 07 00 00 00 07 00 00 00",
            "03 00 00 00 00 00 00 00 5f 5f 74 65 78 74 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "10 00 00 00 00 00 00 00 d0 01 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 04 00 80 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 63 6f 6d 70 61 63",
            "74 5f 75 6e 77 69 6e 64 5f 5f 4c 44 00 00 00 00",
            "00 00 00 00 00 00 00 00 10 00 00 00 00 00 00 00",
            "60 00 00 00 00 00 00 00 e0 01 00 00 03 00 00 00",
            "e8 02 00 00 03 00 00 00 00 00 00 02 00 00 00 00",
            "00 00 00 00 00 00 00 00 5f 5f 65 68 5f 66 72 61",
            "6d 65 00 00 00 00 00 00 5f 5f 54 45 58 54 00 00",
            "00 00 00 00 00 00 00 00 70 00 00 00 00 00 00 00",
            "a8 00 00 00 00 00 00 00 40 02 00 00 03 00 00 00",
            "00 00 00 00 00 00 00 00 0b 00 00 68 00 00 00 00",
            "00 00 00 00 00 00 00 00 24 00 00 00 10 00 00 00",
            "00 06 0a 00 00 00 00 00 02 00 00 00 18 00 00 00",
            "00 03 00 00 04 00 00 00 40 03 00 00 10 00 00 00",
            "0b 00 00 00 50 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 04 00 00 00 04 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "55 48 89 e5 53 5b 5d c3 41 54 53 41 56 c3 c3 90",
            "00 00 00 00 00 00 00 00 08 00 00 00 01 00 01 01",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "08 00 00 00 00 00 00 00 06 00 00 00 15 0c 02 02",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "0e 00 00 00 00 00 00 00 01 00 00 00 00 00 00 04",
            "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "14 00 00 00 00 00 00 00 01 7a 52 00 01 78 10 01",
            "10 0c 07 08 90 01 00 00 24 00 00 00 1c 00 00 00",
            "70 ff ff ff ff ff ff ff 08 00 00 00 00 00 00 00",
            "00 41 0e 10 86 02 43 0d 06 41 83 03 00 00 00 00",
            "24 00 00 00 44 00 00 00 50 ff ff ff ff ff ff ff",
            "06 00 00 00 00 00 00 00 00 42 0e 10 8c 02 41 83",
            "03 42 8e 04 00 00 00 00 1c 00 00 00 6c 00 00 00",
            "2e ff ff ff ff ff ff ff 01 00 00 00 00 00 00 00",
            "00 0e 10 08 00 00 00 00 1c 00 00 00 8c 00 00 00",
            "0f ff ff ff ff ff ff ff 01 00 00 00 00 00 00 00",
            "00 00 00 00 00 00 00 00 40 00 00 00 01 00 00 06",
            "20 00 00 00 01 00 00 06 00 00 00 00 01 00 00 06",
            "0a 00 00 00 0f 01 00 00 00 00 00 00 00 00 00 00",
            "07 00 00 00 0f 01 00 00 08 00 00 00 00 00 00 00",
            "04 00 00 00 0f 01 00 00 0e 00 00 00 00 00 00 00",
            "01 00 00 00 0f 01 00 00 0f 00 00 00 00 00 00 00",
            "00 5f 6b 00 5f 68 00 5f 67 00 5f 66 00 00 00 00",
        ],
    );
}

#[cfg(feature = "x86")]
#[test]
fn section_numbers_fit_n_sect() {
    let mut src = String::new();
    // __text is section 1. The last symbol uses every bit of n_sect.
    for i in 2..=255 {
        src.push_str(&format!(".section __DATA,__s{i}\n"));
    }
    src.push_str("_last: .byte 1\n");
    let bytes = macho_for("x86_64", &src).unwrap();
    let nlist = bytes.len() - 8 - 16;
    assert_eq!(bytes[nlist + 5], 255);
    src.push_str(".section __DATA,__extra\n");
    let err = macho_for("x86_64", &src).unwrap_err();
    assert!(err.contains("255 sections"), "{err}");
}

#[cfg(feature = "x86")]
#[test]
fn symbols_share_string_table_suffixes() {
    let bytes = macho_for("x86_64", "tail:\n_longtail:\nlongtail: .space 16\n").unwrap();
    assert!(bytes.ends_with(b"\0_longtail\0\0\0\0\0\0"));
    let nlist = bytes.len() - 16 - 3 * 16;
    for (i, offset) in [6u32, 1, 2].into_iter().enumerate() {
        let at = nlist + i * 16;
        assert_eq!(&bytes[at..at + 4], &offset.to_le_bytes());
    }
}

/// Check the bit fields directly against Apple's mach-o/arm/reloc.h.
/// In particular, both halves of a 32-bit addend survive the split.
#[cfg(feature = "arm")]
mod armv7 {
    use super::macho_for;

    const TEXT: usize = 28 + 56; // mach_header and segment_command
    const DATA: usize = TEXT + 68;

    fn word(bytes: &[u8], pos: usize) -> u32 {
        u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap())
    }

    fn field(bytes: &[u8], section: usize, offset: usize) -> u32 {
        word(bytes, word(bytes, section + 40) as usize + offset)
    }

    fn reloc(bytes: &[u8], section: usize, index: usize) -> (u32, u32) {
        assert!(index < word(bytes, section + 52) as usize);
        let at = word(bytes, section + 48) as usize + index * 8;
        (word(bytes, at), word(bytes, at + 4))
    }

    #[test]
    fn split_addends_keep_each_instruction_and_the_complementary_half() {
        let bytes = macho_for(
            "armv7",
            "
            .arm
            movw r2, :lower16:(_ext+0x12348765)
            movt r2, :upper16:(_ext+0x12348765)
            .thumb
            movw r9, :lower16:(_ext-0x123456)
            movt r9, :upper16:(_ext-0x123456)
        ",
        )
        .unwrap();
        assert_eq!(word(&bytes, 0), 0xfeed_face);
        assert_eq!((word(&bytes, 4), word(&bytes, 8)), (12, 9));
        assert_eq!(field(&bytes, TEXT, 0), 0xe308_2765);
        assert_eq!(field(&bytes, TEXT, 4), 0xe341_2234);
        // T32 imm4:i:imm3:imm8, with the low halfword stored first.
        let thumb_immediate = |offset| {
            let w = field(&bytes, TEXT, offset);
            assert_eq!((w >> 24) & 15, 9);
            ((w & 15) << 12) | ((w & 0x400) << 1) | ((w >> 20) & 0x700) | ((w >> 16) & 255)
        };
        assert_eq!(thumb_immediate(8), 0xcbaa);
        assert_eq!(thumb_immediate(12), 0xffed);
        assert_eq!(word(&bytes, TEXT + 52), 8);
        for (length, other) in [0x1234, 0x8765, 0xffed, 0xcbaa].into_iter().enumerate() {
            let i = 6 - length * 2;
            let len = (length as u32) << 25;
            assert_eq!(
                reloc(&bytes, TEXT, i),
                (4 * length as u32, 0x8800_0000 | len)
            );
            assert_eq!(reloc(&bytes, TEXT, i + 1), (other, 0x10ff_ffff | len));
        }
    }

    #[test]
    fn scattered_difference_records_name_both_addresses() {
        let bytes = macho_for(
            "thumbv7",
            "
            .thumb
            Lhere:
            movw r1, :lower16:(_d-(Lhere+12))
            movt r1, :upper16:(_d-(Lhere+12))
            .data
            _d: .long Lhere-_d
        ",
        )
        .unwrap();
        // Text occupies bytes 0..8. The split difference is 8-12 = -4.
        assert_eq!(reloc(&bytes, TEXT, 0), (0xb900_0004, 8));
        assert_eq!(reloc(&bytes, TEXT, 1), (0xb100_fffc, 0));
        assert_eq!(reloc(&bytes, TEXT, 2), (0xa900_0000, 8));
        assert_eq!(reloc(&bytes, TEXT, 3), (0xa100_ffff, 0));
        assert_eq!(field(&bytes, DATA, 0), (-8_i32) as u32);
        assert_eq!(reloc(&bytes, DATA, 0), (0xa200_0000, 0));
        assert_eq!(reloc(&bytes, DATA, 1), (0xa100_0000, 8));
    }

    #[test]
    fn branch_pc_bias_and_thumb_function_addresses() {
        let bytes = macho_for(
            "armv7",
            "
            .arm
            bl _thumb
            .thumb
            nop
            .globl _thumb
            .thumb_func _thumb
            _thumb:
            blx _external
            bl _arm
            .arm
            _arm: bx lr
            .data
            .long _thumb
        ",
        )
        .unwrap();
        // The first call reaches an address congruent to 2 mod 4. The linker
        // must see the symbol and be able to select BLX.
        assert_eq!(field(&bytes, TEXT, 0), 0xebff_fffe);
        assert_eq!(reloc(&bytes, TEXT, 2).1 >> 24, 0x5d);
        // The Thumb BLX at byte 6 is relative to Align(PC,4) = 8.
        assert_eq!(field(&bytes, TEXT, 6), 0xeffc_f7ff);
        assert_eq!(reloc(&bytes, TEXT, 1).1 >> 24, 0x6d);
        assert_eq!(reloc(&bytes, TEXT, 0).1 >> 24, 0x65);
        assert_eq!(field(&bytes, DATA, 0), 7);
        let symtab = 28 + word(&bytes, 32) as usize;
        assert_eq!(word(&bytes, symtab), 2);
        let thumb = word(&bytes, symtab + 8) as usize + 12;
        assert_eq!(word(&bytes, thumb + 4) >> 16, 8);
        assert_eq!(word(&bytes, thumb + 8), 6);
    }

    #[test]
    fn thumb_function_aliases_keep_the_instruction_set_independently_of_desc() {
        let cases = include_str!("../tools/macho-diff/armv7-programs.txt");
        let src = crate::common::corpus_case(cases, "Thumb aliases and raw descriptors");
        let bytes = macho_for("armv7", src).unwrap();
        // Only the MOVW/MOVT pair needs relocations. Both branches to
        // Thumb aliases resolve locally, including the narrow branch.
        assert_eq!(word(&bytes, TEXT + 52), 4);
        assert_eq!(field(&bytes, TEXT, 12), 0xe300_1001);
        assert_eq!(field(&bytes, DATA, 0), 0); // local definition
        assert_eq!(field(&bytes, DATA, 4), 1); // global alias
        assert_eq!(field(&bytes, DATA, 8), 3); // global alias with offset
        assert_eq!(field(&bytes, DATA, 12), 20); // raw descriptor alone

        let src =
            crate::common::corpus_case(cases, "Thumb marker survives a replacement descriptor");
        let bytes = macho_for("armv7", src).unwrap();
        assert_eq!(field(&bytes, DATA, 0), 1);
        assert_eq!(field(&bytes, DATA, 4), 1);
        let symtab = 28 + word(&bytes, 32) as usize;
        let first = word(&bytes, symtab + 8) as usize;
        for entry in [first, first + 12] {
            assert_eq!(word(&bytes, entry + 4) >> 16, 0);
        }
    }

    #[test]
    fn thumb_branch_to_the_current_instruction_stays_narrow() {
        let bytes = macho_for("thumbv7", "b.n .\nb.n .+4").unwrap();
        assert_eq!(field(&bytes, TEXT, 0), 0xe000_e7fe);
        assert_eq!(word(&bytes, TEXT + 52), 0);
    }

    #[test]
    fn reject_fields_without_a_linker_representation() {
        for src in [
            ".thumb_func Lmissing",
            ".quad _ext",
            ".arm\nadr r0, _ext",
            ".arm\nldr r1, _ext",
            ".thumb\nb.n _ext",
            ".thumb\nbeq.w _ext",
            ".arm\nmovt r1, :upper16:(_ext-.)",
            ".thumb\nmovw r1, :lower16:(_ext+0x100000000)",
            ".arm\nbl _ext+1",
            ".thumb\nblx _ext+2",
        ] {
            assert!(macho_for("armv7", src).is_err(), "accepted {src}");
        }
    }
}
