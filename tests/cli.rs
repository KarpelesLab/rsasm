//! Target and output selection, including the defaults used by the driver.
#[cfg(all(feature = "link", feature = "x86"))]
#[path = "cli/link.rs"]
mod linking;

#[cfg(feature = "x86")]
fn run(args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
        .args(args)
        .args(["--hex", "examples/hello.s"])
        .output()
        .unwrap()
}

#[cfg(feature = "x86")]
#[test]
fn triples_use_the_longest_matching_architecture() {
    for name in ["x86-64-linux-gnu", "x86_64-linux-gnu"] {
        let object = run(&["-a", name]);
        assert!(object.status.success(), "{object:?}");
        assert!(object.stdout.starts_with(b"7f 45 4c 46 02"));
    }
}

#[cfg(feature = "x86")]
#[test]
fn bigobj_can_be_forced_only_with_coff_output() {
    let empty = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
            .args(args)
            .args(["--hex", "-"])
            .output()
            .unwrap()
    };
    let result = empty(&["-mbig-obj", "-a", "x86_64-pc-windows-msvc"]);
    assert!(result.status.success(), "{result:?}");
    assert!(result.stdout.starts_with(
        b"00 00 ff ff 02 00 64 86 00 00 00 00 c7 a1 ba d1\nee ba a9 4b af 20 fa f6 6a a4 dc b8"
    ));
    let result = empty(&["-f", "win32", "--mbig-obj"]);
    assert!(result.status.success(), "{result:?}");
    assert!(result.stdout.starts_with(b"00 00 ff ff 02 00 4c 01"));
    let result = empty(&["-a", "x86-64", "-mbig-obj"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("requires COFF"));
}

#[cfg(feature = "x86")]
#[test]
fn explicit_word_size_must_agree_with_target() {
    for (target, fmt) in [("x86-64", "elf32"), ("i386", "win64"), ("i386", "macho64")] {
        let result = run(&["-a", target, "-f", fmt]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("incompatible"));
    }
}

#[cfg(feature = "x86")]
#[test]
fn explicit_base_is_only_for_flat_images() {
    for flags in [
        &["--base", "0"][..],
        &["--base", "0x1000", "-f", "coff"],
        &["-a", "x86-64-apple-macos", "--base", "0"],
        &["--base", "1", "--link"],
        &["-f", "bin", "--link", "--base", "0"],
    ] {
        let result = run(flags);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("--base"));
    }
    for fmt in ["bin", "ihex"] {
        let result = run(&["-a", "x86-64", "--base", "0x1000", "-f", fmt]);
        assert!(result.status.success(), "{result:?}");
    }
}

#[cfg(feature = "riscv")]
#[test]
fn riscv_target_names_select_their_initial_isa() {
    for width in [32, 64] {
        for (profile, flags) in [("i", 0), ("e", 8), ("g", 4), ("gc", 5), ("imac", 1)] {
            let target = rsasm::arch::lookup(&format!("rv{width}{profile}")).unwrap();
            let state = target.initial_state();
            assert_eq!(state.bits, width);
            assert_eq!(target.elf_flags(&state), flags);
        }
        assert!(rsasm::arch::lookup(&format!("rv{width}i_zunknown")).is_none());
    }
}

#[cfg(feature = "retro")]
#[test]
fn flat_targets_report_the_format_before_a_relocation_failure() {
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
        .args(["-a", "unsp11", "--hex", "tools/vasm-check/cases/unsp11.s"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("-f bin"));
}

#[test]
fn advertised_targets_are_unique_and_selectable() {
    let mut names = std::collections::HashSet::new();
    for name in rsasm::arch::available() {
        assert!(names.insert(name), "duplicate --list-arch entry {name}");
        assert!(
            rsasm::arch::lookup(name).is_some(),
            "unrecognized --list-arch entry {name}"
        );
    }
}

#[cfg(feature = "riscv")]
#[test]
fn riscv_flags_use_the_last_setting_for_each_option() {
    let src = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("riscv-flags.s");
    std::fs::write(&src, "la a0, ext\ncall helper\n").unwrap();
    let object = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
            .args(args)
            .args(["-a", "riscv64-unknown-elf", "--hex"])
            .arg(&src)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        out.stdout
    };
    let default = object(&[]);
    let pic = object(&["-fPIC"]);
    let both = object(&["-fpic", "-mno-relax"]);
    assert_ne!(default, pic);
    assert_ne!(pic, both);
    assert_eq!(
        object(&["--mno-relax", "-fPIC", "-mrelax", "-fno-pic"]),
        default
    );
    assert_eq!(
        object(&["--fno-pic", "--mrelax", "-mno-relax", "--fpic"]),
        both
    );
    std::fs::remove_file(src).unwrap();
}

#[cfg(feature = "x86")]
#[test]
fn compiler_x86_relax_relocation_switch() {
    let object = |flags: &[&str]| {
        let mut args = vec!["--64", "-o", "-", "-"];
        args.extend_from_slice(flags);
        let o = pipe(&args, b"movq ext@GOTPCREL(%rip), %rax\n");
        assert!(o.status.success(), "{o:?}");
        o.stdout
    };
    let default = object(&[]);
    let off = object(&["-mrelax-relocations=no"]);
    assert_ne!(off, default);
    assert_eq!(
        default,
        object(&["-mrelax-relocations=no", "-mrelax-relocations=YES"])
    );
    assert_eq!(off, object(&["--mrelax-relocations=no"]));
    assert!(!run(&["--64", "-mrelax-relocations=maybe"]).status.success());
}

#[cfg(feature = "x86")]
#[test]
fn reject_riscv_flags_on_x86() {
    for arg in ["-fpic", "-mno-relax"] {
        let out = run(&["-a", "x86-64", arg]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains(arg));
    }
}

#[cfg(feature = "riscv")]
#[test]
fn riscv_csr_checks_are_opt_in_warnings() {
    let src = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("riscv-checks.s");
    std::fs::write(&src, "csrw cycle, a0\n").unwrap();
    let check = |options: &[&str]| {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
            .args(["-a", "riscv64", "-march=rv64i_zicsr", "--hex"])
            .args(options)
            .arg(&src)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        String::from_utf8_lossy(&result.stderr).contains("read-only CSR")
    };
    assert!(!check(&[]));
    assert!(check(&["-mcsr-check"]));
    assert!(!check(&["--mcsr-check", "-mno-csr-check"]));
    std::fs::remove_file(src).unwrap();
}

#[cfg(any(feature = "x86", feature = "sparc", feature = "avr"))]
fn pipe(args: &[&str], source: &[u8]) -> std::process::Output {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_rsasm"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let write = child.stdin.take().unwrap().write_all(source);
    let output = child.wait_with_output().unwrap();
    // An invalid option can make rsasm exit before it reads any source.
    if let Err(err) = write {
        assert!(
            err.kind() == std::io::ErrorKind::BrokenPipe
                && output.status.code().is_some_and(|code| code != 0),
            "writing rsasm stdin failed: {err}, {output:?}"
        );
    }
    output
}

#[cfg(feature = "x86")]
fn x86_binary(flags: &[&str], source: &str) -> std::process::Output {
    let mut args = vec!["--64", "-f", "bin", "-o", "-"];
    args.extend_from_slice(flags);
    pipe(&args, source.as_bytes())
}

#[cfg(feature = "x86")]
#[test]
fn gnu_x86_syntax_switches() {
    for (flags, text, expected) in [
        (
            &["-msyntax=intel"][..],
            "mov %rax,%rbx",
            &[0x48, 0x89, 0xd8][..],
        ),
        (
            &["-mnaked-reg", "-msyntax=intel"],
            "mov rax,rbx",
            &[0x48, 0x89, 0xd8],
        ),
        (
            &["-msyntax=att", "-mnaked-reg"],
            "mov rax,rbx",
            &[0x48, 0x89, 0xc3],
        ),
        (
            &["-mindex-reg"],
            "mov (%rax,%riz,2),%eax",
            &[0x8b, 0x04, 0x60],
        ),
    ] {
        let out = x86_binary(flags, text);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, expected);
    }
    for (flags, text) in [
        (&["-msyntax=intel"][..], "mov rax,rbx"),
        (&["-mnaked-reg"], ".att_syntax prefix\nmov rax,rbx"),
        (
            &["-mindex-reg"],
            ".disallow_index_reg\nmov (%rax,%riz,2),%eax",
        ),
        (&["-msyntax=wrong"], "nop"),
    ] {
        assert!(!x86_binary(flags, text).status.success());
    }
}

#[cfg(feature = "x86")]
#[test]
fn gnu_x86_optimization_levels() {
    let bytes = |flags: &[&str], source: &str| {
        let out = x86_binary(flags, source);
        assert!(out.status.success(), "{source}: {out:?}");
        out.stdout
    };
    let src = "movq $0xffffffff,%rax\nsubq %r14,%r14\nandq $127,%rdi";
    let expected = [
        0xb8, 0xff, 0xff, 0xff, 0xff, 0x45, 0x29, 0xf6, 0x83, 0xe7, 0x7f,
    ];
    for level in ["-O", "-O1", "-O2", "-Os"] {
        assert_eq!(bytes(&[level], src), expected);
        assert_eq!(bytes(&[level, "-O0"], src), bytes(&[], src));
        assert_eq!(
            bytes(
                &[level],
                ".intel_syntax noprefix\nmov rax,0xffffffff\nsub r14,r14\nand rdi,127"
            ),
            expected
        );
    }
    assert_eq!(
        bytes(&["-O"], "lea (%r9d),%rax\nmovslq %eax,%rax\nbtw $7,%ax"),
        [0x41, 0x8b, 0xc1, 0x48, 0x98, 0x0f, 0xba, 0xe0, 7]
    );
    assert_eq!(
        bytes(&["-O2"], "testq $127,%rdi\nshlq $1,%rsi\nandq %rcx,%rcx"),
        [0xf7, 0xc7, 127, 0, 0, 0, 0x48, 1, 0xf6, 0x48, 0x85, 0xc9]
    );
    assert_eq!(
        bytes(&["-Os"], "testq $127,%rdi\nshlq $1,%rsi\nandq %rcx,%rcx"),
        [0x40, 0xf6, 0xc7, 127, 0x48, 0xd1, 0xe6, 0x48, 0x21, 0xc9]
    );
    assert_eq!(
        bytes(&["-O"], "xor %r17,%r17,%r18\nlock xchg %rax,(%rdi)"),
        [0xd5, 0x50, 0x31, 0xd2, 0x48, 0x87, 7]
    );
    assert_eq!(
        bytes(&["-O"], "vpxord %zmm1,%zmm1,%zmm2\nvmovdqa64 %ymm1,%ymm2"),
        [0xc5, 0xf1, 0xef, 0xd1, 0xc5, 0xfd, 0x6f, 0xd1]
    );
    assert!(!x86_binary(&["-O2"], "lock xorq %rax,%rax").status.success());
    assert!(!x86_binary(&["-O2"], "movq $1,%eax").status.success());
}

#[cfg(feature = "x86")]
#[test]
fn gnu_x86_lane_zero_rewrites_keep_unaligned_stores() {
    let source = r#"
        pextrd $0,%xmm1,%edx
        vextractps $0,%xmm1,(%rdx)
        vextractf128 $0,%ymm1,%xmm2
        vextracti64x4 $0,%zmm1,(%rdx)
        insertps $0,%xmm1,%xmm2
        vinsertps $0xce,(%rcx),%xmm2,%xmm2
        vinsertps $0xff,%xmm1,%xmm2,%xmm3
    "#;
    let out = x86_binary(&["-O2"], source);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        out.stdout,
        [
            0x66, 0x0f, 0x7e, 0xca, 0xc5, 0xfa, 0x11, 0x0a, 0xc5, 0xf8, 0x29, 0xca, 0xc5, 0xfe,
            0x7f, 0x0a, 0xf3, 0x0f, 0x10, 0xd1, 0xc5, 0xfa, 0x10, 0x11, 0xc5, 0xe0, 0x57, 0xdb,
        ]
    );
}

#[cfg(feature = "x86")]
#[test]
fn gnu_x86_optimization_respects_explicit_encodings_and_register_semantics() {
    let unchanged = [
        "{nooptimize} movq $1,%rax",
        "{nooptimize} lock xchg %rax,(%rdi)",
        "{nooptimize} shlq $1,%rsi",
        "{nf} xorq %rdi,%rdi",
        "movabsq $1,%rax",
        "movq $-1,%rax",
        "movq $0x100000000,%rax",
        "movq $1,(%rax)",
        "andq $-1,%rax",
        "testq $1,(%rax)",
        "xorw %ax,%ax",
        "orl %edx,%edx",
        "shlq %cl,%rax",
        "shld $1,%edx,%eax",
        "vpxord %zmm1,%zmm1,%zmm2{%k3}",
        "vmovdqa64 %ymm1,128(%rsi)",
        "vmovdqa32 %xmm21,%xmm2",
        "vmovdqa32 (%r18),%zmm1",
        "vpcmpeqq %zmm2,%zmm2,%k1",
        "vextracti64x4 $1,%zmm1,(%rdx)",
        "vextractf64x4 $0,%zmm1,%ymm2{%k1}",
        "insertps $0xff,(%rcx),%xmm2",
        "{evex} vmovdqa32 %xmm1,%xmm2",
    ]
    .join("\n");
    let plain = x86_binary(&[], &unchanged);
    assert!(plain.status.success(), "{plain:?}");
    for level in ["-O", "-O2", "-Os"] {
        let out = x86_binary(&[level], &unchanged);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, plain.stdout, "{level}");
    }
}

#[cfg(feature = "x86")]
#[test]
fn gnu_x86_encoding_switches() {
    let hle = "xacquire lock addl $1,(%rax)";
    assert!(x86_binary(&["-march=generic64+hle"], hle).status.success());
    assert!(!x86_binary(&["-march=+hle+nohle"], hle).status.success());
    assert!(!x86_binary(&["-march=+unknown"], "nop").status.success());
    let omit = "-momit-lock-prefix=yes";
    let fences = "-mfence-as-lock-add=yes";
    for (flags, text, expected) in [
        (&[omit][..], "lock\nlock addl $1,(%rax)", &[0x83, 0, 1][..]),
        (&[omit], "xacquire lock addl $1,(%rax)", &[0xf2, 0x83, 0, 1]),
        (
            &[omit, "-momit-lock-prefix=no"],
            "lock addl $1,(%rax)",
            &[0xf0, 0x83, 0, 1],
        ),
        (&[fences], "lfence", &[0xf0, 0x83, 4, 0x24, 0]),
        (&[fences], ".code32\nmfence", &[0xf0, 0x83, 4, 0x24, 0]),
        (
            &[fences, "-mfence-as-lock-add=no"],
            "sfence",
            &[0x0f, 0xae, 0xf8],
        ),
        (
            &["-madd-bnd-prefix"],
            "jmp .\njnz .\nret",
            &[0xf2, 0xeb, 0xfd, 0xf2, 0x75, 0xfd, 0xf2, 0xc3],
        ),
        (
            &["-muse-unaligned-vector-move"],
            "movaps %xmm0,%xmm1\nvmovdqa64 (%rax),%zmm17",
            &[0x0f, 0x10, 0xc8, 0x62, 0xe1, 0xfe, 0x48, 0x6f, 0x08],
        ),
    ] {
        let out = x86_binary(flags, text);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, expected, "{text}");
    }
    for (flags, text) in [
        (&[omit][..], "lock nop"),
        (&[omit], "lock addl %ecx,%edx"),
        (&[fences], ".code16\nlfence"),
        (&[fences, omit], "mfence"),
        (&["-mfence-as-lock-add=x"], "nop"),
        (&["-momit-lock-prefix=x"], "nop"),
    ] {
        assert!(
            !x86_binary(flags, text).status.success(),
            "{flags:?} {text}"
        );
    }
}

#[cfg(feature = "x86")]
#[test]
fn gcc_x86_options_select_the_machine_and_stack_marker() {
    let src = b".extern helper\ncall helper\n";
    for (mode, class, machine) in [("--32", 1, 3), ("--64", 2, 62), ("--x32", 1, 62)] {
        let o = pipe(&[mode, "--noexecstack", "-o", "-", "-"], src);
        assert!(o.status.success(), "{o:?}");
        assert_eq!(o.stdout[4], class);
        assert_eq!(&o.stdout[18..20], &[machine, 0]);
        assert!(o.stdout.split(|&b| b == 0).any(|s| s == b".note.GNU-stack"));
    }
    assert!(!run(&["-a", "i386", "--64"]).status.success());
    assert!(!run(&["--64", "-f", "elf32"]).status.success());
    assert!(
        !run(&["--64", "--noexecstack", "-f", "coff"])
            .status
            .success()
    );
}

#[cfg(feature = "x86")]
#[test]
fn x32_selects_a_distinct_elf_abi() {
    for options in [
        &["-a", "x32"][..],
        &["--x32", "-a", "x86_64"],
        &["-a", "x86_64-linux-gnux32"],
        &["--x32", "-f", "elf32"],
        &["-f", "elfx32"],
    ] {
        let mut args = options.to_vec();
        args.extend(["-o", "-", "-"]);
        let out = pipe(&args, b"movq %rsi,%rax\n");
        assert!(out.status.success(), "{options:?} {out:?}");
        assert_eq!(out.stdout[4], 1);
        assert_eq!(out.stdout[18..20], [62, 0]);
    }
    let nasm = pipe(
        &["-d", "nasm", "-f", "elfx32", "-o", "-", "-"],
        b"%ifnidn __OUTPUT_FORMAT__,elfx32\n%error wrong format\n%endif\nmov rax,rdi\n",
    );
    assert!(nasm.status.success(), "{nasm:?}");
    for options in [
        &["-a", "i386", "--x32"][..],
        &["--64", "-f", "elfx32"],
        &["--x32", "-f", "elf64"],
        &["--x32", "-f", "coff"],
        &["--x32", "-f", "macho"],
        &["--x32", "-f", "bin"],
    ] {
        assert!(!run(options).status.success(), "{options:?}");
    }
}

#[cfg(feature = "x86")]
#[test]
fn gcc_debug_prefix_maps_accept_both_argument_forms() {
    let src = b".file 1 \"/build/project/file.s\"\n.loc 1 1\nnop\n";
    let o = pipe(
        &[
            "--64",
            "--debug-prefix-map=/build=/old",
            "--debug-prefix-map",
            "/build=/new",
            "-o",
            "-",
            "-",
        ],
        src,
    );
    assert!(o.status.success(), "{o:?}");
    let strings = String::from_utf8_lossy(&o.stdout);
    assert!(strings.contains("/new/project"));
    assert!(!strings.contains("/build/project"));
    assert!(!strings.contains("/old/project"));
    let o = run(&["--64", "--debug-prefix-map=invalid"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("OLD=NEW"));
}

#[cfg(feature = "x86")]
#[test]
fn standard_streams_preserve_binary_bytes_and_separate_errors() {
    let o = pipe(
        &["-a", "x86-64", "-f", "bin", "-o", "-", "--", "-"],
        b"mov $42,%eax\nret\n",
    );
    assert!(o.status.success(), "{o:?}");
    assert_eq!(o.stdout, [0xb8, 42, 0, 0, 0, 0xc3]);
    assert!(o.stderr.is_empty());
    let o = pipe(&["-a", "x86-64", "-f", "bin", "--hex", "-"], b".byte 0,255");
    assert_eq!(o.stdout, b"00 ff\n");
    let o = pipe(&["-a", "x86-64", "-o", "-", "-"], b"invalid_instruction");
    assert!(!o.status.success());
    assert!(o.stdout.is_empty());
    assert!(String::from_utf8_lossy(&o.stderr).contains("<stdin>"));
    let o = pipe(&["-a", "x86-64", "-", "-"], b"");
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("only be read once"));
}

#[cfg(feature = "sparc")]
#[test]
fn sparc_memory_models_set_the_elf_header_through_the_driver() {
    for (arg, flags) in [("-TSO", 0), ("--PSO", 1), ("-RMO", 2)] {
        let o = pipe(&["-a", "sparcv9", "--RMO", arg, "-o", "-", "-"], b"nop");
        assert!(o.status.success(), "{o:?}");
        assert_eq!(&o.stdout[48..52], &[0, 0, 0, flags]);
    }
    assert!(
        !pipe(&["-a", "sparc", "-PSO", "-o", "-", "-"], b"nop")
            .status
            .success()
    );
}

#[cfg(feature = "avr")]
#[test]
fn avrasm_command_line_defines_substitute_tokens() {
    let o = pipe(
        &[
            "-a", "avr", "-d", "avrasm2", "-D", "dest=r16", "-D", "n=42", "-f", "bin", "-o", "-",
            "-",
        ],
        b"ldi dest,n",
    );
    assert!(o.status.success(), "{o:?}");
    assert_eq!(o.stdout, [0x0a, 0xe2]);
}

#[cfg(feature = "x86")]
#[test]
fn compiler_pipes_and_command_line_definitions() {
    let out = pipe(
        &[
            "--64",
            "-f",
            "bin",
            "-o",
            "-",
            "--defsym=lo=-1",
            "--defsym",
            "hi=0x23",
            "-v",
        ],
        b".byte lo,hi\n",
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, [255, 35]);
    assert!(String::from_utf8_lossy(&out.stderr).contains(env!("CARGO_PKG_VERSION")));
    for arg in ["--defsym=x", "--defsym=x=", "--defsym==1"] {
        assert!(!run(&[arg]).status.success(), "{arg}");
    }
    let version = run(&["--version"]);
    assert!(version.status.success());
    assert_eq!(
        version.stdout,
        format!("rsasm {}\n", env!("CARGO_PKG_VERSION")).as_bytes()
    );
}

#[cfg(feature = "x86")]
#[test]
fn oversized_gnu_data_constants_follow_the_visible_warning_policy() {
    // Clang has written these as DW_AT_const_value for _BitInt variables.
    let source = ".byte 256, 800, 1088\n";
    let strict = x86_binary(&["--no-warn"], source);
    assert!(!strict.status.success());
    assert!(strict.stdout.is_empty());
    assert!(String::from_utf8_lossy(&strict.stderr).contains("does not fit"));
    let normal = x86_binary(&["--warn-truncate"], source);
    assert!(normal.status.success(), "{normal:?}");
    assert_eq!(normal.stdout, [0, 0x20, 0x40]);
    let log = String::from_utf8_lossy(&normal.stderr);
    assert_eq!(log.matches("warning:").count(), 3, "{log}");
    assert!(log.contains("value 800 truncated to 0x20"), "{log}");
    assert!(log.contains("<stdin>:1:12"), "{log}");
    let fatal = x86_binary(&["--warn-truncate", "--fatal-warnings"], source);
    assert!(!fatal.status.success());
    assert!(fatal.stdout.is_empty());
    assert!(String::from_utf8_lossy(&fatal.stderr).contains("warnings treated as errors"));
    let quiet = x86_binary(
        &["--no-warn", "--warn-truncate", "--fatal-warnings"],
        source,
    );
    assert!(quiet.status.success(), "{quiet:?}");
    assert_eq!(quiet.stdout, normal.stdout);
    assert!(quiet.stderr.is_empty());
}

#[cfg(feature = "x86")]
#[test]
fn x86_instruction_truncation_warns_by_default() {
    let src = "movb $256,%al\nmovw $-65536,%ax\nmovl $(1<<32)+4,%eax\n";
    let normal = x86_binary(&[], src);
    assert!(normal.status.success(), "{normal:?}");
    assert_eq!(normal.stdout, [0xb0, 0, 0x66, 0xb8, 0, 0, 0xb8, 4, 0, 0, 0]);
    let log = String::from_utf8_lossy(&normal.stderr);
    assert_eq!(log.matches("warning:").count(), 3, "{log}");
    assert!(log.contains("immediate 256 truncated to 0x0 in 8 bits"));
    assert!(log.contains("immediate -65536 truncated to 0x0 in 16 bits"));
    assert!(log.contains("immediate 4294967300 truncated to 0x4 in 32 bits"));
    assert_eq!(x86_binary(&["--warn-truncate"], src), normal);
    let fatal = x86_binary(&["--fatal-warnings"], src);
    assert!(!fatal.status.success() && fatal.stdout.is_empty());
    let quiet = x86_binary(&["--no-warn", "--fatal-warnings"], src);
    assert!(quiet.status.success() && quiet.stderr.is_empty());
    assert_eq!(quiet.stdout, normal.stdout);
    for invalid in [
        "movb $n,%al\n.set n,256",
        "shll $256,%eax",
        "addq $0xffffffff,%rax",
    ] {
        assert!(
            !x86_binary(&["--no-warn"], invalid).status.success(),
            "{invalid}"
        );
    }
}

#[cfg(feature = "x86")]
#[test]
fn x86_narrow_immediates_follow_the_source_dialect() {
    // GAS recognizes sign-extended words and dwords, including for Intel syntax.
    let good = x86_binary(
        &["--fatal-warnings"],
        "movb $-255,%al\nmovb $0xff01,%al\nmovw $0xffff0001,%ax\n\
         .intel_syntax noprefix\nmov al,0xffffffff\nadd ax,0xffff\nadd eax,0xffffffff\n",
    );
    assert!(good.status.success(), "{good:?}");
    assert_eq!(
        good.stdout,
        [
            0xb0, 1, 0xb0, 1, 0x66, 0xb8, 1, 0, 0xb0, 0xff, 0x66, 0x83, 0xc0, 0xff, 0x83, 0xc0,
            0xff
        ]
    );
    let nasm = x86_binary(
        &["-d", "nasm"],
        "mov al,0xffff\nadd eax,strict byte 255\npush byte 128\nadd ax,0xffff\nadd eax,0xffffffff\n",
    );
    assert!(nasm.status.success(), "{nasm:?}");
    assert_eq!(
        nasm.stdout,
        [
            0xb0, 0xff, 0x83, 0xc0, 0xff, 0x6a, 0x80, 0x66, 0x83, 0xc0, 0xff, 0x83, 0xc0, 0xff
        ]
    );
    let log = String::from_utf8_lossy(&nasm.stderr);
    assert_eq!(log.matches("warning:").count(), 3, "{log}");
    assert!(log.contains("immediate 65535 truncated to 0xff"));
    assert!(log.contains("immediate 255 becomes -1"));
    assert!(log.contains("immediate 128 becomes -128"));
}

#[cfg(feature = "x86")]
#[test]
fn nasm_warns_when_an_unsigned_byte_control_wraps() {
    let src = "shl al,-1\nshl eax,256\nint -1\nenter -1,-1\nxabort -1\nint 3\n";
    let nasm = x86_binary(&["-d", "nasm"], src);
    assert!(nasm.status.success(), "{nasm:?}");
    assert_eq!(
        nasm.stdout,
        [
            0xc0, 0xe0, 0xff, 0xc1, 0xe0, 0, 0xcd, 0xff, 0xc8, 0xff, 0xff, 0xff, 0xc6, 0xf8, 0xff,
            0xcd, 3
        ]
    );
    let log = String::from_utf8_lossy(&nasm.stderr);
    assert_eq!(log.matches("warning:").count(), 4, "{log}");
    let fatal = x86_binary(&["-d", "nasm", "--fatal-warnings"], src);
    assert!(!fatal.status.success() && fatal.stdout.is_empty());
}

#[cfg(feature = "x86")]
#[test]
fn warn_truncate_is_limited_to_unmodified_gnu_data_constants() {
    for source in [
        "ret $65536",
        "loop far\n.space 300\nfar:",
        ".set x,0x110000000\n.long x@GOT",
        ".byte x\n.set x,800",
        ".byte x\n.space 300\nx:",
        ".byte 09",
        ".quad 0x10000000000000000+symbol",
        ".byte 0x100000000000000000000000000000000",
        ".bss\n.quad 0x10000000000000000",
        ".byte 1/0",
        ".bss\n.byte 256",
        ".struct\n.byte 256",
    ] {
        let strict = x86_binary(&[], source);
        let warn = x86_binary(&["--warn-truncate"], source);
        assert!(!strict.status.success(), "{source}");
        assert_eq!(warn, strict, "{source}");
    }
    let foreign = x86_binary(&["-d", "8bit", "--warn-truncate"], ".byte 256");
    assert!(!foreign.status.success());
    assert!(String::from_utf8_lossy(&foreign.stderr).contains("does not fit"));
    let rel = pipe(&["--32", "--warn-truncate", "-o", "-"], b".byte ext+600\n");
    assert!(!rel.status.success());
    assert!(String::from_utf8_lossy(&rel.stderr).contains("field it is relocated in"));
}

#[cfg(feature = "x86")]
#[test]
fn warning_policy_applies_only_to_visible_warnings() {
    let assemble = |flags: &[&str], source: &[u8]| {
        let mut args = vec!["--64", "-f", "bin", "-o", "-"];
        args.extend_from_slice(flags);
        pipe(&args, source)
    };
    let source = b".warning \"check this\"\n.byte 42\n";
    for suppress in ["-W", "--no-warn"] {
        let out = assemble(&["--fatal-warnings", suppress], source);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, [42]);
        assert!(out.stderr.is_empty());
        let out = assemble(&[suppress, "--warn"], source);
        assert!(out.status.success());
        assert_eq!(out.stdout, [42]);
        assert!(String::from_utf8_lossy(&out.stderr).contains("check this"));
        let out = assemble(&[suppress, "--warn", "--fatal-warnings"], source);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("check this"));
        let out = assemble(&[suppress], b".error \"bad code\"\n");
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("bad code"));
    }
}

#[cfg(feature = "x86")]
#[test]
fn dwarf_cie_version_raises_the_current_line_version_but_does_not_enable_g() {
    let build = |flags: &[&str]| {
        let mut args = vec!["--64", "-o", "-"];
        args.extend_from_slice(flags);
        let out = pipe(&args, b".cfi_startproc\nnop\n.cfi_endproc\n");
        assert!(out.status.success(), "{out:?}");
        out.stdout
    };
    let cie = "--gdwarf-cie-version=4";
    let frames = build(&[cie]);
    assert_eq!(frames, build(&["-gdwarf-cie-version", "4"]));
    assert!(!frames.windows(11).any(|w| w == b".debug_line"));
    assert_eq!(build(&["-g", cie]), build(&[cie, "--gdwarf-4"]));
    assert_eq!(build(&[cie, "-g"]), build(&[cie, "--gdwarf-2"]));
    assert_ne!(build(&["-g", cie]), build(&[cie, "-g"]));
    assert_eq!(build(&["--gdwarf-5", cie]), build(&[cie, "--gdwarf-5"]));
    for arg in ["0", "2", "5", "3ab", ""] {
        let out = run(&[&format!("--gdwarf-cie-version={arg}")]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("expected 1, 3 or 4"));
    }
}

#[cfg(feature = "x86")]
#[test]
fn gdwarf_sections_splits_existing_elf_debug_output() {
    let src = b".section .text.other,\"ax\"\nnop\n";
    let plain = pipe(&["--64", "--gdwarf-sections", "-o", "-"], src);
    assert!(plain.status.success());
    assert!(!plain.stdout.windows(11).any(|w| w == b".debug_line"));
    for flag in ["--gdwarf-sections", "-gdwarf-sections"] {
        let split = pipe(&["--64", flag, "-g", "-o", "-"], src);
        assert!(split.status.success());
        assert!(
            split
                .stdout
                .windows(22)
                .any(|w| w == b".debug_line.text.other")
        );
    }
    for format in ["coff", "macho", "bin"] {
        let out = pipe(
            &["--64", "--gdwarf-sections", "-f", format, "-o", "-"],
            b"nop\n",
        );
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("requires ELF"),
            "{out:?}"
        );
    }
}

#[cfg(feature = "x86")]
#[test]
fn clang_dwarf_options_use_the_requested_version() {
    let src = b".file 1 \"foo.c\"\n.loc 1 1\nnop\n";
    for version in 2..=5 {
        let build = |flag: &str| {
            let out = pipe(&["--64", flag, "-o", "-"], src);
            assert!(out.status.success(), "{out:?}");
            assert!(out.stdout.windows(11).any(|b| b == b".debug_line"));
            out.stdout
        };
        assert_eq!(
            build(&format!("-gdwarf-{version}")),
            build(&format!("--gdwarf-{version}"))
        );
    }
}

#[cfg(feature = "x86")]
#[test]
fn compiler_comments_can_contain_raw_bytes_but_operands_must_be_utf8() {
    let flags = ["--64", "-f", "bin", "-o", "-"];
    let src = b".byte 240 # \xf0\n.byte 192 /* \xc0 */ , 255 // \xff\n.ascii \"\xef\xbf\xbd\"\n";
    let out = pipe(&flags, src);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, [240, 192, 255, 0xef, 0xbf, 0xbd]);
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("raw-comment.s");
    std::fs::write(&path, src).unwrap();
    let file = std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
        .args(flags)
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(file.status.success(), "{file:?}");
    assert_eq!(file.stdout, out.stdout);
    for bad in [
        b".ascii \"#\xff\"\n".as_slice(),
        b".byte 1 /* \xff */\n.ascii \"\xf0\"\n",
        b"bad\xc0: ret\n",
    ] {
        let out = pipe(&flags, bad);
        assert!(!out.status.success(), "{out:?}");
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("invalid UTF-8"));
    }
}

#[cfg(feature = "x86")]
#[test]
fn print_uses_stdout_unless_reserved_for_assembled_output() {
    let src = b".print \"hello\"\n.byte 1\n";
    let path = std::env::temp_dir().join(format!("rsasm-print-{}.bin", std::process::id()));
    let o = pipe(
        &["--64", "-f", "bin", "-o", path.to_str().unwrap(), "-"],
        src,
    );
    assert!(o.status.success(), "{o:?}");
    assert_eq!(o.stdout, b"hello\n");
    assert!(o.stderr.is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), [1]);
    std::fs::remove_file(path).unwrap();
    let o = pipe(&["--64", "-f", "bin", "-o", "-", "-"], src);
    assert!(o.status.success(), "{o:?}");
    assert_eq!(o.stdout, [1]);
    assert_eq!(o.stderr, b"hello\n");
    let o = pipe(&["--64", "-f", "bin", "--hex", "-"], src);
    assert!(o.status.success(), "{o:?}");
    assert_eq!(o.stdout, b"01\n");
    assert_eq!(o.stderr, b"hello\n");
}

#[cfg(feature = "x86")]
#[test]
fn keep_locals_does_not_consume_the_input_argument() {
    let source = b".Lkept: nop\nremove_me=4\n";
    for flag in ["-L", "--keep-locals"] {
        let out = pipe(
            &[
                flag,
                "--strip-local-absolute",
                "--elf-stt-common=yes",
                "--64",
                "-o",
                "-",
                "-",
            ],
            source,
        );
        assert!(out.status.success(), "{out:?}");
        assert!(out.stdout.windows(7).any(|s| s == b".Lkept\0"));
        assert!(!out.stdout.windows(9).any(|s| s == b"remove_me"));
    }
    let out = pipe(&["--64", "-o", "-", "-"], source);
    assert!(out.status.success(), "{out:?}");
    assert!(!out.stdout.windows(7).any(|s| s == b".Lkept\0"));
    assert!(out.stdout.windows(9).any(|s| s == b"remove_me"));
}

#[cfg(feature = "x86")]
#[test]
fn nested_response_files_keep_argument_order_and_literal_input_names() {
    use std::fs;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("response-files");
    fs::create_dir_all(dir.join("flags")).unwrap();
    fs::write(
        dir.join("flags/outer"),
        "--32 @'inner flags' -o out\\ file.bin",
    )
    .unwrap();
    fs::write(dir.join("inner flags"), "--64 -f bin\r\n\"one file.s\"").unwrap();
    fs::write(dir.join("one file.s"), "mov %rax,%rax\n").unwrap();
    fs::write(dir.join("literal"), ".error\n").unwrap();
    fs::write(dir.join("@literal"), "ret\n").unwrap();
    fs::write(dir.join("@no-response"), "nop\n").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
        .current_dir(&dir)
        .args(["@flags/outer", "@no-response", "--", "@literal"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read(dir.join("out file.bin")).unwrap(),
        [0x48, 0x89, 0xc0, 0x90, 0xc3]
    );
}

#[test]
fn response_files_diagnose_cycles_and_incomplete_arguments() {
    use std::fs;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("response-errors");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("other"), "@./first").unwrap();
    for (text, expected) in [
        ("@other", "recursive response file"),
        ("@.", "not a regular file"),
        ("--64 'broken", "unterminated quote"),
        ("--64 \\", "trailing backslash"),
        ("--64 \0", "NUL byte"),
    ] {
        fs::write(dir.join("first"), text).unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
            .current_dir(&dir)
            .arg("@first")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(expected),
            "{out:?}"
        );
    }
}

#[cfg(feature = "x86")]
#[test]
fn alternate_starts_in_gnu_altmacro_mode_until_disabled() {
    let source = r#"
        .macro emit prefix,n
          prefix&_size = n
          .byte prefix&_size
        .endm
        emit first, %(2+3)
        .noaltmacro
        .macro normal x
          .byte \x
        .endm
        normal x=7
    "#;
    let out = x86_binary(&["--alternate"], source);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, [5, 7]);
    assert!(!run(&["--alternate", "-d", "nasm"]).status.success());
}

#[cfg(feature = "x86")]
#[test]
fn section_name_substitution_is_optional_unquoted_and_single_pass() {
    let source = br#"
        .macro exceptions
          .section %S.exception,"a"
          .byte 1
          .previous
        .endm
        exceptions
        .pushsection %S.tail%S
        .byte 2
        .popsection
        .section .init
        exceptions
        .section "literal%S"
        .section prefix%S
    "#;
    let out = pipe(&["--64", "--sectname-subst", "-o", "-"], source);
    assert!(out.status.success(), "{out:?}");
    for name in [
        ".text.exception",
        ".text.tail.text",
        ".init.exception",
        "literal%S",
        "prefixliteral%S",
    ] {
        let expected = format!("{name}\0");
        assert!(
            out.stdout
                .windows(expected.len())
                .any(|w| w == expected.as_bytes()),
            "{name}"
        );
    }
    let out = pipe(&["--64", "-o", "-"], b".section %S.exception\n");
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.windows(13).any(|w| w == b"%S.exception\0"));
    let out = pipe(
        &["--64", "--sectname-subst", "-o", "-"],
        &b".section %S%S\n".repeat(19),
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("expanded section name"));
    assert!(!run(&["--sectname-subst", "-f", "coff"]).status.success());
}

#[cfg(feature = "avr")]
#[test]
fn optional_tail_padding_is_independent_of_explicit_alignment() {
    let src = b".text\n.balign 8\n.byte 1\n.balign 4,0\n.byte 2\n";
    let mut args = vec!["-a", "avr", "-f", "bin", "-o", "-"];
    let out = pipe(&args, src);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, [1, 0, 0, 0, 2, 0, 0, 0]);
    for flag in ["--no-pad-sections", "-no-pad-sections"] {
        args.push(flag);
        let out = pipe(&args, src);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, [1, 0, 0, 0, 2]);
        args.pop();
    }
}

#[cfg(feature = "x86")]
#[test]
fn elf_size_check_can_downgrade_nonconstant_sizes_to_warnings() {
    let assemble = |flags: &[&str]| {
        let mut args = vec!["--64", "-o", "-"];
        args.extend_from_slice(flags);
        pipe(&args, b"f: nop\n.size f,missing-f\n.long f@SIZE\n")
    };
    let warn = "--size-check=warning";
    for flags in [
        &[][..],
        &[warn, "--size-check=error"],
        &[warn, "--fatal-warnings"],
    ] {
        let out = assemble(flags);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("`.size` expression"));
    }
    let out = assemble(&[warn]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("using zero"));
    let quiet = assemble(&[warn, "--no-warn", "--fatal-warnings"]);
    assert!(quiet.status.success(), "{quiet:?}");
    assert!(quiet.stderr.is_empty());
    assert_eq!(out.stdout, quiet.stdout);
    assert!(!run(&["--size-check=no"]).status.success());
    assert!(!run(&["--reloc-section-sym=yes"]).status.success());
    assert!(
        !run(&["--reloc-section-sym=none", "-f", "coff"])
            .status
            .success()
    );
}

#[cfg(feature = "sparc")]
#[test]
fn sparc_pic_is_independent_of_the_memory_model() {
    let src = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("sparc-flags.s");
    std::fs::write(&src, "set ext,%o0\ncall helper\n").unwrap();
    let object = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
            .args(args)
            .args(["-a", "sparcv9", "--hex"])
            .arg(&src)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        out.stdout
    };
    let pic = object(&["-K", "PIC", "-RMO"]);
    assert_eq!(pic, object(&["-RMO", "-KPIC"]));
    assert_eq!(pic, object(&["-RMO", "-fPIC"]));
    assert_ne!(pic, object(&["-RMO"]));
    assert_ne!(pic, object(&["-KPIC"]));
    assert_eq!(object(&["-KPIC", "-fno-pic"]), object(&[]));
    std::fs::remove_file(src).unwrap();
}
