//! Macros: `.macro`, `.rept`, `.irp`, `.irpc`.

#![cfg(feature = "x86")]

mod common;
use common::*;

#[test]
fn a_macro_substitutes_its_parameters() {
    assert_eq!(
        text(".macro two a, b\n.byte \\a\n.byte \\b\n.endm\ntwo 1, 2\n"),
        vec![1, 2]
    );
    // Invoked more than once, with different arguments each time.
    assert_eq!(
        text(".macro one x\n.byte \\x\n.endm\none 1\none 2\none 3\n"),
        vec![1, 2, 3]
    );
}

#[test]
fn macros_expand_to_instructions_not_just_data() {
    let expanded = text(".macro ret2\nnop\nret\n.endm\nret2\n");
    assert_eq!(expanded, text("nop\nret\n"));
}

#[test]
fn arguments_may_be_named_defaulted_or_required() {
    assert_eq!(
        text(".macro m a, b=7\n.byte \\a, \\b\n.endm\nm 1\n"),
        vec![1, 7]
    );
    assert_eq!(
        text(".macro m a, b=7\n.byte \\a, \\b\n.endm\nm 1, 2\n"),
        vec![1, 2]
    );
    // Named arguments may be given out of order.
    assert_eq!(
        text(".macro m a, b\n.byte \\a, \\b\n.endm\nm b=2, a=1\n"),
        vec![1, 2]
    );
    // An omitted argument with no default expands to nothing.
    assert_eq!(text(".macro m a, b\n.byte \\a\n.endm\nm 5\n"), vec![5]);
    // `:req` makes omitting it an error.
    let e = errors(".macro m a:req\n.byte \\a\n.endm\nm\n");
    assert!(e.contains("requires an argument for `a`"), "{e}");
}

#[test]
fn vararg_absorbs_the_rest_of_the_line() {
    assert_eq!(
        text(".macro m first, rest:vararg\n.byte \\first\n.byte \\rest\n.endm\nm 1, 2, 3, 4\n"),
        vec![1, 2, 3, 4]
    );
}

#[test]
fn the_invocation_counter_makes_labels_unique() {
    // The reason expansion is textual: `\@` has to paste into an identifier.
    let out = text(".macro loopy\n.L\\@_top:\n  jmp .L\\@_top\n.endm\nloopy\nloopy\n");
    // Two independent two-byte self-jumps; if the labels had collided the
    // second would have been a duplicate-symbol error.
    assert_eq!(out, vec![0xeb, 0xfe, 0xeb, 0xfe]);
}

#[test]
fn the_empty_paste_ends_a_parameter_name() {
    assert_eq!(
        text(".macro m p\n\\p\\()_x = 3\n.byte \\p\\()_x\n.endm\nm foo\n"),
        vec![3]
    );
}

#[test]
fn string_literals_survive_expansion() {
    // A body full of escapes must not be mangled by the substituter.
    assert_eq!(
        text(".macro m\n.ascii \"a\\nb\"\n.endm\nm\n"),
        b"a\nb".to_vec()
    );
}

#[test]
fn macros_may_call_other_macros() {
    assert_eq!(
        text(
            ".macro inner v\n.byte \\v\n.endm\n.macro outer a, b\ninner \\a\ninner \\b\n.endm\nouter 4, 5\n"
        ),
        vec![4, 5]
    );
}

#[test]
fn a_macro_may_be_defined_inside_another() {
    // The inner `.endm` must not terminate the outer body.
    assert_eq!(
        text(".macro maker\n.macro made\n.byte 9\n.endm\n.endm\nmaker\nmade\n"),
        vec![9]
    );
}

#[test]
fn exitm_leaves_the_expansion_early() {
    assert_eq!(
        text(".macro m\n.byte 1\n.exitm\n.byte 2\n.endm\nm\n.byte 3\n"),
        vec![1, 3]
    );
    // ...and only the innermost one.
    assert_eq!(
        text(
            ".macro inner\n.byte 1\n.exitm\n.byte 2\n.endm\n.macro outer\ninner\n.byte 3\n.endm\nouter\n"
        ),
        vec![1, 3]
    );
}

#[test]
fn labels_on_the_invocation_line_belong_to_the_call_site() {
    assert_eq!(
        text("here: .macro m\n.byte 1\n.endm\nstart: m\n.byte start\n"),
        vec![1, 0]
    );
}

#[test]
fn rept_repeats_its_body() {
    assert_eq!(text(".rept 3\n.byte 7\n.endr\n"), vec![7, 7, 7]);
    assert_eq!(text(".rept 0\n.byte 7\n.endr\n"), Vec::<u8>::new());
    // Nested repeats.
    assert_eq!(
        text(".rept 2\n.rept 3\n.byte 1\n.endr\n.endr\n"),
        vec![1; 6]
    );
}

#[test]
fn irp_walks_a_list_and_irpc_walks_characters() {
    assert_eq!(text(".irp v, 1, 2, 3\n.byte \\v\n.endr\n"), vec![1, 2, 3]);
    assert_eq!(
        text(".irpc c, abc\n.ascii \"\\c\"\n.endr\n"),
        b"abc".to_vec()
    );
    // Omitting the list supplies a single blank argument.
    assert_eq!(text(".irp v\n.ifb \\v\n.byte 1\n.endif\n.endr"), [1]);
}

#[test]
fn a_repeat_inside_a_macro_does_not_end_it() {
    assert_eq!(
        text(".macro m n\n.rept 2\n.byte \\n\n.endr\n.endm\nm 6\n"),
        vec![6, 6]
    );
}

#[test]
fn purgem_removes_a_definition() {
    // After purging, the name is an instruction again rather than a macro.
    let out = text(".macro nop\n.byte 0xcc\n.endm\nnop\n.purgem nop\nnop\n");
    assert_eq!(out, vec![0xcc, 0x90]);
    let asm = assemble(
        r#"
        .macro Foo
        .byte 1
        .endm
        .macro bar
        .byte 2
        .endm
        .purgem
        foo
        BAR
        .purgem "FOO",nosuch,BaR,
        .macro foo
        .byte 3
        .endm
        .macro BAR
        .byte 4
        .endm
        FOO
        bar
    "#,
    );
    let diag = asm.diags.render(&asm.sm, false);
    assert!(!asm.diags.has_errors(), "{diag}");
    assert!(
        diag.contains("no macro named `nosuch`") && diag.contains("missing macro name"),
        "{diag}"
    );
    assert_eq!(section(&asm, ".text"), [1, 2, 3, 4]);
    assert!(errors(".purgem 123").contains("symbol name"));
    assert!(errors(".purgem foo bar").contains("trailing"));
}

#[test]
fn macros_are_inert_inside_a_false_conditional() {
    assert_eq!(
        text(".if 0\n.macro m\n.byte 1\n.endm\n.endif\n.byte 2\n"),
        vec![2]
    );
}

#[test]
fn skipped_gas_operands_do_not_decode_macro_escapes() {
    let src = r#"
        .if 0
        .macro ignored x
        "\x": .ascii "\x"
        .byte '\x
        .endm
        .ifc "\x", "\x"
        .elseif '\x
        .endif
        .elseif '\n == 10
        .byte 42
        .elseif '\x
        .err
        .endif
    "#;
    let asm = assemble(src);
    assert!(asm.diags.is_empty(), "{}", asm.diags.render(&asm.sm, false));
    assert_eq!(section(&asm, ".text"), [42]);
    assert!(errors(".if 0\n.elseif '\\x\n.endif").contains("hex digit"));
}

#[test]
fn quoted_macro_labels_expand_before_validation() {
    let src = r#"
        .macro put x
        "\x": .ascii "\x"
        .endm
        put A
        put B
        .byte "B" - "A"
    "#;
    assert_eq!(text(src), [65, 66, 1]);
    assert!(errors(".macro m\n\"\": .byte 1\n.endm\nm").contains("nonempty symbol"));
}

#[test]
fn errors_are_reported_rather_than_looping_forever() {
    assert!(errors(".macro m\n.byte 1\n").contains("unterminated"));
    assert!(errors(".rept 2\n.byte 1\n").contains("unterminated"));
    assert!(errors(".endm\n").contains("without a matching"));
    assert!(errors(".endr\n").contains("without a matching"));
    assert!(errors(".exitm\n").contains("outside a macro"));
    assert!(errors(".macro\n.endm\n").contains("needs a name"));
    assert!(errors(".macro m a, a\n.endm\n").contains("duplicate"));
    assert!(errors(".macro m a:bogus\n.endm\n").contains("qualifier"));
    assert!(errors(".macro m\n.endm\n.macro m\n.endm\n").contains("already defined"));
    assert!(errors(".rept -1\n.endr\n").contains("negative"));
    assert!(errors(".rept x\n.endr\n").contains("absolute"));
    assert!(errors(".macro m a\n.byte \\a\n.endm\nm 1, 2\n").contains("argument"));
}

#[test]
fn recursion_is_bounded() {
    // Unbounded recursion must be diagnosed, not run out of stack.
    let e = errors(".macro r\nr\n.endm\nr\n");
    assert!(e.contains("nested too deeply"), "{e}");
}

#[test]
fn a_diagnostic_inside_a_macro_names_the_macro() {
    let e = errors(".macro m\nfrobnicate\n.endm\nm\n");
    assert!(e.contains("frobnicate"), "{e}");
    assert!(
        e.contains("<macro m>"),
        "the location should name the macro: {e}"
    );
}

#[test]
fn macro_parameters_can_select_a_branch_or_exit_the_expansion() {
    let src = r#"
        .macro emit key, val
        .ifc \key,%rax
          .ifb \val
            .exitm
          .endif
          .byte \val
        .elseif 0
          .err
        .else
          .ifnes "\key","skip"
            .byte 9
          .endif
        .endif
        .endm
        .if 1
        emit %rax
        emit %rax,4
        emit skip
        emit other
        .else
        .err
        .endif
    "#;
    assert_eq!(text(src), [4, 9]);
}

#[test]
fn gas_keeps_empty_slots_and_accepts_space_separated_parameters() {
    let src = r#"
        .macro triple first=1 second=2 last=3
        .byte \first,\second,\last
        .endm
        triple ,10
        triple 11,,13
        triple "",,15
        triple 4 5 6
        triple 1 + 2, (8 + 1), 4 * 2
        triple 7, last = 5
        triple second=9 first=8
    "#;
    assert_eq!(
        text(src),
        [
            1, 10, 3, 11, 2, 13, 1, 2, 15, 4, 5, 6, 3, 9, 8, 7, 2, 5, 8, 9, 3
        ]
    );
}

#[test]
fn gas_quoted_arguments_and_defaults_can_contain_spaces_and_commas() {
    let src = r#"
        .macro emit op="a,b"
        .ascii "[\op]"
        .endm
        emit
        emit "two words"
        emit op="x,y"
        .macro assemble line
        \line
        .endm
        assemble ".byte 1,2"
    "#;
    assert_eq!(text(src), b"[a,b][two words][x,y]\x01\x02");
}

#[test]
fn gas_checks_macro_argument_order_qualifiers_and_missing_values() {
    let definition = ".macro m a : req, b = 1\n.endm";
    for (call, message) in [
        ("m ,2", "requires an argument"),
        ("m \"\",2", "requires an argument"),
        ("m a=1,2", "positional argument after"),
        ("m no=3", "unknown macro argument"),
        ("m 1,2,3", "too many arguments"),
    ] {
        let e = errors(&format!("{definition}\n{call}"));
        assert!(e.contains(message), "{e}");
    }
    for definition in [".macro m,", ".macro m x,", ".macro m ,,x", ".macro m x,,y"] {
        let e = errors(&format!("{definition}\n.endm"));
        assert!(e.contains("macro parameter"), "{e}");
    }
}

#[test]
fn gas_macro_defaults_are_local_to_each_definition_and_call() {
    let src = r#"
        .macro emit x=11, y=12
        .byte \x, \y, \+
        .if \x-11
        .purgem emit
        .endif
        .endm
        emit
        emit y=6
        emit 2
        .macro emit x=3, y=4
        .byte \x, \y, \+
        .endm
        emit
    "#;
    assert_eq!(text(src), [11, 12, 0, 11, 6, 1, 2, 12, 2, 3, 4, 0]);
}

#[test]
fn gas_macro_counters_are_zero_based_and_local_counts_reset_on_redefinition() {
    let src = r#"
        .macro first n
        .byte \@,\+
        .ifgt \n - 1
        first \n-1
        .endif
        .endm
        .macro second
        .byte \@,\+
        .endm
        first 2
        second
        first 1
        .purgem first
        .macro first
        .byte \@,\+
        .endm
        first
    "#;
    assert_eq!(text(src), [0, 0, 1, 1, 2, 0, 3, 2, 4, 0]);
}

#[test]
fn gas_substitutes_macro_parameters_before_decoding_string_escapes() {
    let src = r#"
        .macro m x, arg
        .ascii "\x&arg&_\(arg)"
        .byte \ arg
        .endm
        m hello, 8
    "#;
    let asm = assemble(src);
    assert_eq!(section(&asm, ".text"), b"hello8_arg\x08");
    assert!(asm.diags.is_empty());
    assert!(errors(".macro m\n.ascii \"\\(oops\"\n.endm\nm").contains("missing"));
}

#[test]
fn altmacro_evaluates_absolute_arguments_and_binds_by_position() {
    let src = r#"
        .altmacro
        .set n,3
        .macro nums a=%(2+1),b=<4>
        .byte a,b
        .endm
        nums
        nums %(n * 4), %1<<3
        nums %(1<2), %-7
        nums %((1 < 3) > 0),%2+3
        .byte 1 < 2, 2 << 2
        .macro show x,y
        .ascii "x:y"
        .endm
        show y=5,9
    "#;
    assert_eq!(text(src), b"\x03\x04\x0c\x08\xff\xf9\x00\x05\xff\x08y=5:9");
    let e = errors(".altmacro\n.macro m val\n.endm\nm %missing");
    assert!(e.contains("absolute"), "{e}");
}

#[test]
fn altmacro_string_delimiters_nest_and_allow_literal_punctuation() {
    let src = r#"
        .altmacro
        .macro raw message
        .ascii "message"
        .endm
        raw <hello, world>
        RAW <4.3 !> 5.4!!>
        raw <x!<b!>!!>
        raw <x<y>z>
        raw <ab><cd>
        .macro quoted arg
        .ascii arg
        .endm
        quoted "a!!"
        quoted <"a!>b">
        quoted 'ok!!'
    "#;
    assert_eq!(text(src), b"hello, world4.3 > 5.4!x<b>!x<y>zabcda!a>bok!");
    let e = errors(".altmacro\n.macro m val\n.endm\nm <a!>");
    assert!(e.contains("unterminated"), "{e}");
}

#[test]
fn altmacro_local_names_are_unique_and_do_not_escape_their_invocation() {
    let src = r#"
        .altmacro
        .macro jump val
        LOCAL here,done
        here:
        .byte val
        jmp done
        .byte 9
        done:
        jmp here
        .endm
        jump 3
        JUMP %2*4
        .macro names
        .ascii "local "
        local local
        .ascii "local"
        .endm
        names
        names
        here:
        done:
    "#;
    assert_eq!(
        text(src),
        b"\x03\xeb\x01\x09\xeb\xfa\x08\xeb\x01\x09\xeb\xfalocal .LL0005local .LL0006"
    );
    for declarations in ["LOCAL n", "LOCAL x,x", "LOCAL x\nlocal x"] {
        let e = errors(&format!(".altmacro\n.macro m n\n{declarations}\n.endm\nm"));
        assert!(e.contains("duplicate"), "{e}");
    }
}

#[test]
fn altmacro_is_an_assembly_setting_at_the_call_site() {
    let src = r#"
        .macro switch
        .altmacro
        .endm
        .macro m arg
        .ascii "arg|\arg"
        .endm
        .if 0
        .altmacro
        .endif
        m arg=8
        switch
        .if 0
        .noaltmacro
        .endif
        m 9
        .macro .seq prefix,val
        prefix&_n=val
        .byte prefix&_n
        .endm
        here: .seq x, %3+4
        .seq y, %(-1)
        .noaltmacro
        m arg=10
        .byte 'a
    "#;
    assert_eq!(text(src), b"arg|89|9\x07\xffarg|10a");
}

#[test]
fn gas_rept_evaluates_counts_and_preserves_escaped_inner_counters() {
    let src = r#"
        n=2
        .rept n+1
        .byte \+
        .rept 2
        .byte \+,\\+
        .endr
        .endr
        .rep 0x2
        .byte 9
        .endr
    "#;
    assert_eq!(
        text(src),
        [0, 0, 0, 0, 1, 1, 1, 0, 1, 1, 2, 2, 0, 2, 1, 9, 9]
    );
    assert!(errors(".rept 0x7fffffffffffffff\n.byte 1\n.endr").contains("excessive"));
}

#[test]
fn gas_irp_and_irpc_preserve_empty_items_and_quoted_spaces() {
    let src = r#"
        .irp v,,a,,b,
        .ascii "\+[\v]"
        .endr
        .irp v, "a b", "c,d" z
        .ascii "\+[\v]"
        .endr
        .irpc c, " ab" cd " ef" ""
        .ascii "\c"
        .endr
        .irpc c
        .ascii "\+[\c]"
        .endr
        .irpc c,""
        .err
        .endr
    "#;
    assert_eq!(text(src), b"0[]1[a]2[]3[b]0[a b]1[c,d]2[z] abcd ef0[]");
}

#[test]
fn gas_irp_honors_alternate_arguments_and_bare_substitution() {
    let src = r#"
        .altmacro
        .irp item, <a,b>,%(3*4)
        .ascii "item&_\+"
        .endr
        .irpc c,AB
        .ascii "c&_\+"
        .endr
    "#;
    assert_eq!(text(src), b"a,b_012_1A_0B_1");
}
