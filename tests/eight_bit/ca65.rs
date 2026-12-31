//! Scoped names, procedures, aggregate type declarations and allocations.

use super::{Case, check, errors};

#[test]
fn ca65_lexical_scopes_and_procedures() {
    let programs = &[
        Case {
            name: "repeatable procedure labels and sizes",
            reference: "ca65 2.19 and ld65",
            src: r#"        jsr Read
        jsr Write
.proc Read
loop:   lda $2000
        bne loop
        rts
.endproc
.proc Write
loop:   sta $2000
        bne loop
        rts
.endproc
        .word Read::loop,Write::loop
        .byte .sizeof(Read),.sizeof(Write)
"#,
            bytes: "20 06 00 20 0c 00 ad 00 20 d0 fb 60 8d 00 20 d0 fb 60 06 00 0c 00 06 06",
        },
        Case {
            name: "nested namespaces, sibling and root selectors",
            reference: "ca65 2.19 and ld65",
            src: r#"value = 7
.scope io
value = 8
.scope read
port = 9
.endscope
.scope write
        .byte value,read::port,::value
.endscope
.endscope
        .byte io :: read :: port, ::io::value
"#,
            bytes: "08 09 07 09 08",
        },
        Case {
            name: "local forward shadowing and implicit parent lookup",
            reference: "ca65 2.19 and ld65",
            src: r#"color = $1234
.scope outer
.scope inner
        lda color,x
        .byte color
        .word next
color = $34
.endscope
next = $1234
.endscope
        lda color,x
"#,
            bytes: "bd 34 00 34 34 12 bd 34 12",
        },
        Case {
            name: "an outer name can set the addressing width",
            reference: "ca65 2.19 and ld65",
            src: r#"small = $20
.scope either
        lda small,x
small = $21
.endscope
.scope abs_only
        lda a:small,x
small = $1122
.endscope
"#,
            bytes: "b5 21 bd 22 11",
        },
        Case {
            name: "anonymous scopes, conditionals and cheap locals",
            reference: "ca65 2.19 and ld65",
            src: r#".if 0
.proc ignored
.endif
.scope
temp=3
        lda #temp
.endscope
.scope
temp=4
        lda #temp
.endscope
.proc Count
@again: dey
        bne @again
.endproc
"#,
            bytes: "a9 03 a9 04 88 d0 fd",
        },
        Case {
            name: "nearest previously declared scope wins",
            reference: "ca65 2.19 and ld65",
            src: r#".scope foo
bar=3
.endscope
.scope outer
        lda #foo::bar
.scope foo
bar=2
.endscope
        lda #foo::bar
        lda #::foo::bar
.endscope
"#,
            bytes: "a9 03 a9 02 a9 03",
        },
        Case {
            name: "qualified forward and external assignment",
            reference: "ca65 2.19 and ld65",
            src: r#".scope regs
        .word regs::code
.endscope
regs::code = $abcd
        .word regs::code
"#,
            bytes: "cd ab cd ab",
        },
        Case {
            name: "root jumps and nested procedure lengths",
            reference: "ca65 2.19 and ld65",
            src: r#"entry:  nop
.proc top
        jmp ::entry
.proc sub
        jsr ::entry
        rts
.endproc
        jsr sub
        .byte .sizeof(sub)
.endproc
        .byte .sizeof(top),.sizeof(top::sub)
"#,
            bytes: "ea 4c 00 00 20 00 00 60 20 04 00 04 0b 04",
        },
        Case {
            name: "outside references and parent procedures",
            reference: "ca65 2.19 and ld65",
            src: r#".proc outer
.proc inner
        jsr helper
        jsr outer
.endproc
helper: rts
.endproc
        .word outer,outer::inner,outer::helper
"#,
            bytes: "20 06 00 20 00 00 60 00 00 00 00 06 00",
        },
        Case {
            name: "nonlocal constants",
            reference: "ca65 2.19 and ld65",
            src: r#"base=$1234
.scope outer
        .word base
        .word ::base
        .ifdef base
        .byte 1
        .endif
.endscope
"#,
            bytes: "34 12 34 12",
        },
        Case {
            name: "read across scope before its definition",
            reference: "ca65 2.19 and ld65",
            src: r#".scope foo
        .byte bar
.endscope
foo::bar=5
"#,
            bytes: "05",
        },
        Case {
            name: "constant shadowing after earlier use",
            reference: "ca65 2.19 and ld65",
            src: r#"val = 3
.scope outer
        .byte val
val = 4
        .byte val
.endscope
"#,
            bytes: "04 04",
        },
    ];
    for cpu in ["6502", "65c02", "65816", "45gs02"] {
        check(cpu, programs);
    }
}

#[test]
fn ca65_scopes_validate_paths_and_nesting() {
    for (src, message) in [
        (".proc\n", "expected a name"),
        (".proc Foo\n.endscope\n", "no open `.scope`"),
        (".scope Foo\n.endproc\n", "no open `.proc`"),
        (".proc missing\n", "unclosed `.proc`"),
        (".scope\n", "unclosed `.scope`"),
        (".scope Foo\n.endscope extra\n", "unexpected tokens"),
        (
            ".scope Foo\n.endscope\n.proc Foo\n.endproc\n",
            "duplicate scope",
        ),
        (".scope Foo\nn=1\nn=2\n.endscope\n", "already defined"),
        (
            ".word future::target\n.scope future\ntarget: nop\n.endscope\n",
            "no such scope",
        ),
        (
            ".scope Foo\nn=3\n.endscope\n.byte .sizeof(Foo)\n",
            "size of",
        ),
        (".scope Foo\nn=3\n.endscope\n.byte n\n", "undefined"),
        (".scope Foo:far\n.endscope\n", "invalid scope address size"),
        (
            ".scope Foo\n.scope child\nv=3\n.endscope\n.endscope\n.scope outer\n.scope Foo\n.endscope\n.byte Foo::child::v\n.endscope\n",
            "no such scope",
        ),
        (
            "small=$20\n.scope Foo\n lda small,x\nsmall=$1234\n.endscope\n",
            "out of range",
        ),
    ] {
        let err = errors("6502", src);
        assert!(err.contains(message), "{src}: {err}");
    }
    errors("z80", ".scope Foo\n.endscope\n");
}

#[test]
fn ca65_structures_and_unions() {
    let declarations = &[
        Case {
            name: "simple",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Point
    left .word
    top .word
.endstruct
.byte Point::left, Point::top, .sizeof(Point), .sizeof(Point::top)
"#,
            bytes: "00 02 04 02",
        },
        Case {
            name: "anonymous",
            reference: "ca65 2.19 and ld65",
            src: r#".struct
    left .word
    top .word
.endstruct
.byte left,top,.sizeof(top)
"#,
            bytes: "00 02 02",
        },
        Case {
            name: "nested",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Outer
    fl .byte
    .struct Pair
        left .word
        top .word
    .endstruct
    end_ .word
.endstruct
.byte Outer::fl,Outer::Pair::left,Outer::Pair::top,Outer::end_,.sizeof(Outer::Pair),.sizeof(Outer)
"#,
            bytes: "00 00 02 05 04 07",
        },
        Case {
            name: "anon nested",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Outer
    fl .byte
    .union
        left .word
        top .byte
    .endunion
    end_ .word
.endstruct
.byte Outer::fl,Outer::left,Outer::top,Outer::end_,.sizeof(Outer)
"#,
            bytes: "00 01 01 03 05",
        },
        Case {
            name: "tag",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Point
    left .word
    top .word
.endstruct
.struct Box
    fl .byte
    pt .tag Point
    color .byte
.endstruct
box: .tag Box
.byte Box::pt,Box::color,.sizeof(Box),.sizeof(Box::pt),.sizeof(box)
"#,
            bytes: "00 00 00 00 00 00 01 05 06 04 06",
        },
        Case {
            name: "tag repeat",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Point
    dimensions .word 2
.endstruct
pts: .tag Point, 3
.byte .sizeof(pts)
"#,
            bytes: "00 00 00 00 00 00 00 00 00 00 00 00 0c",
        },
        Case {
            name: "org",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Reg
 .org $4000
 ctrl .byte
 stat .byte
 .org $4030
 out_ .word
.endstruct
.word Reg::ctrl,Reg::stat,Reg::out_,.sizeof(Reg)
"#,
            bytes: "00 40 01 40 30 40 04 00",
        },
        Case {
            name: "unionorg",
            reference: "ca65 2.19 and ld65",
            src: r#".union Reg
 .org $4000
 ctrl .byte
 stat .byte
 .org $4030
 out_ .word
.endunion
.word Reg::ctrl,Reg::stat,Reg::out_,.sizeof(Reg)
"#,
            bytes: "00 40 00 40 30 40 02 00",
        },
        Case {
            name: "sizes",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Record
 .byte
 value .word 2
 thing .res 3
 pointer .addr
 item .dbyt
 address .faraddr
 d .dword
.endstruct
.byte Record::value,Record::thing,Record::pointer,Record::item,Record::address,Record::d,.sizeof(Record)
"#,
            bytes: "01 05 08 0a 0c 0f 13",
        },
        Case {
            name: "reserved",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Record
 data .word
.endstruct
.byte Record::data
"#,
            bytes: "00",
        },
        Case {
            name: "nested tag count and instance count",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Point
  left .word
  top .word
.endstruct
.struct Line
  ink .byte
  points .tag Point 2
.endstruct
lines: .tag Line, 2
.byte Line::points,.sizeof(Line),.sizeof(Line::points),.sizeof(lines)
"#,
            bytes: "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 01 09 08 12",
        },
        Case {
            name: "anonymous group inherits its offset and named group resets it",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Packet
  .org 10
  .struct
    tag_ .word
  .endstruct
  flags .union Bits
    mask .byte
    wide .word
  .endunion
  data .byte
.endstruct
.byte Packet::tag_,Packet::flags,Packet::Bits::mask,Packet::data
.byte .sizeof(Packet::flags),.sizeof(Packet::Bits),.sizeof(Packet)
"#,
            bytes: "0a 0c 00 0e 02 02 05",
        },
        Case {
            name: "scope-local instance and global tag",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Point
  left .word
  top .word
.endstruct
.scope Scene
item:   .tag ::Point
        .byte .sizeof(item)
.endscope
        .byte .sizeof(Scene::item)
        lda Scene::item+Point::top
"#,
            bytes: "00 00 00 00 04 04 ad 02 00",
        },
        Case {
            name: "constant multiplier and conditionals",
            reference: "ca65 2.19 and ld65",
            src: r#"count = 3
.struct Values
  .if 0
    skipped .dword
  .else
    data .byte ::count
  .endif
  extra .res .sizeof(data)
.endstruct
.byte Values::data,Values::extra,.sizeof(Values)
"#,
            bytes: "00 03 06",
        },
        Case {
            name: "direct-page register layout",
            reference: "ca65 2.19 and ld65",
            src: r#".struct Reg
  .org $2000
  status .byte
  data .word
.endstruct
        lda Reg::status
        sta Reg::data
        .byte .sizeof(Reg)
"#,
            bytes: "ad 00 20 8d 01 20 03",
        },
        Case {
            name: "conditional declaration",
            reference: "ca65 2.19 and ld65",
            src: r#".if 0
  .struct Skipped
    .byte
  .endstruct
.endif
.union Message
  code .byte
  length .word
  address .faraddr
.endunion
.byte Message::code, Message::length, Message::address, .sizeof(Message)
"#,
            bytes: "00 00 00 03",
        },
    ];
    for cpu in ["6502", "65c02", "65816", "45gs02"] {
        check(cpu, declarations);
    }
    check(
        "6502",
        &[Case {
            name: "two-byte allocator spelled as in the ca65 manual",
            reference: "ca65 manual, storage allocator keywords",
            src: ".struct Test\n pair .dbyte 2\n.endstruct\n.byte .sizeof(Test)\n",
            bytes: "04",
        }],
    );
}

#[test]
fn ca65_declaration_errors() {
    for bad in [
        ".struct U\n .word\n",
        ".endunion\n",
        ".union U\n.endstruct\n",
        ".struct U\n foo .byte\n foo .word\n.endstruct\n",
        ".struct U\n value .res\n.endstruct\n",
        ".struct U\n .byte 0\n.endstruct\n",
        ".struct U\n .res -1\n.endstruct\n",
        ".struct U\n .word 2,4\n.endstruct\n",
        ".struct U\n .asciiz\n.endstruct\n",
        ".struct U\n .org unresolved\n.endstruct\n",
        ".struct U\n .org\n.endstruct\n",
        ".struct U\n .dword 0x4000000000000000\n.endstruct\n",
        ".struct U\n .tag U\n.endstruct\n",
        ".tag missing\n",
        ".struct U\n .byte\n.endstruct\n.tag U,0\n",
        ".struct U\n .byte\n.endstruct\n.tag U,\n",
        ".struct U\n .byte\n.endstruct\n.tag U 3\n",
        ".struct U\n .byte\n.endstruct\n.struct S\n .tag U,3\n.endstruct\n",
        ".struct U\n .byte\n.endstruct\n.struct S\n item .tag U\n.endstruct\n.byte S::item::field\n",
        ".proc P\n nop\n.endproc\n.tag P\n",
    ] {
        errors("6502", bad);
    }
}

#[test]
fn sizes_follow_the_statement_that_defined_the_label() {
    check(
        "6502",
        &[
            Case {
                name: "plain data labels retain their size when the next statement merges bytes",
                reference: "ca65 2.19 and ld65",
                src: "here: .byte 1,2,3\n .word 4\nempty:\n .byte 8\n .byte .sizeof(here), .sizeof(empty)\n",
                bytes: "01 02 03 04 00 08 03 00",
            },
            Case {
                name: "scope-relative size of code and reserved storage",
                reference: "ca65 2.19 and ld65",
                src: ".proc T\nloop: lda #1\nbuf: .res 4\n .byte .sizeof(loop),.sizeof(buf)\n.endproc\n .byte .sizeof(T::loop),.sizeof(T::buf),.sizeof(T)\n",
                bytes: "a9 01 00 00 00 00 02 04 02 04 08",
            },
            Case {
                name: "alignment size follows layout",
                reference: "ca65 2.19 and ld65",
                src: ".byte 0\npad: .align 4,0\n.byte .sizeof(pad)\n",
                bytes: "00 00 00 00 03",
            },
        ],
    );
}

#[test]
fn sizeof_resolves_visible_names_before_considering_forward_references() {
    check(
        "6502",
        &[
            Case {
                name: "an already visible label keeps its size",
                reference: "ca65 2.19 and ld65",
                src: "item: .byte 1,2\n.scope Here\n.byte .sizeof(item)\nitem: .byte 7\n.endscope\n",
                bytes: "01 02 02 07",
            },
            Case {
                name: "a scope takes precedence over a closer label",
                reference: "ca65 2.19 and ld65",
                src: ".scope Foo\n.byte 1,2\n.endscope\n.scope Work\nFoo: .byte 5\n.byte .sizeof(Foo)\n.endscope\n",
                bytes: "01 02 05 02",
            },
        ],
    );
}

#[test]
fn forward_sizes_in_expressions() {
    check(
        "6502",
        &[
            Case {
                name: "a procedure, its entry instruction and a string",
                reference: "rsasm extension",
                src: ".byte .sizeof(Target), .sizeof(Target::entry)\n.proc Target\nentry: lda #.sizeof(Text)\nrts\n.endproc\nText: .byte \"abc\"\n",
                bytes: "03 02 a9 03 60 61 62 63",
            },
            Case {
                name: "scoped, global and sibling symbols",
                reference: "rsasm extension",
                src: ".scope First\n.byte .sizeof(item),.sizeof(::item),.sizeof(Second::item)\nitem: .word 1\n.endscope\n.scope Second\nitem: .byte 2,3,4\n.endscope\nitem: nop\n",
                bytes: "02 01 03 01 00 02 03 04 ea",
            },
            Case {
                name: "the enclosing procedure and reserved storage",
                reference: "rsasm extension",
                src: ".proc group\n.byte .sizeof(group),.sizeof(item)\nitem: .res 3\n.endproc\n",
                bytes: "05 03 00 00 00",
            },
            Case {
                name: "a record and a member",
                reference: "rsasm extension",
                src: ".byte .sizeof(Node), .sizeof(Node::pair)\n.struct Node\nflag .byte\npair .word 2\n.endstruct\n",
                bytes: "05 04",
            },
            Case {
                name: "a cheap local and a label on alignment padding",
                reference: "rsasm extension",
                src: "entry: .byte .sizeof(@local),.sizeof(pad)\n@local: .word 1,2\npad: .align 4,0\n",
                bytes: "04 02 01 00 02 00 00 00",
            },
            Case {
                name: "the reservation count also depends on a later label",
                reference: "rsasm extension",
                src: "len=.sizeof(buf)\nlda #len\nbuf: .res .sizeof(Text),$ff\nText: .byte \"abc\"\n",
                bytes: "a9 03 ff ff ff 61 62 63",
            },
            Case {
                name: "scope size in a different segment",
                reference: "rsasm extension, CODE bytes",
                src: ".byte .sizeof(Region)\n.scope Region\n.data\n.word 5,6\n.endscope\n",
                bytes: "04",
            },
        ],
    );
}

#[test]
fn sizeof_rejects_unknown_sizes_and_forward_counts_needed_during_parsing() {
    for src in [
        ".byte .sizeof(missing)\n",
        ".byte .sizeof(value)\nvalue=5\n",
        ".byte .sizeof(Empty)\n.proc Empty\n.endproc\n",
        "entry: .byte .sizeof(@local)\nnext: nop\n@local: .word 1,2\n",
        "item: .byte 7\n.scope Here\nitem=1\n.byte .sizeof(item)\n.endscope\n",
        ".if .sizeof(item)\n.endif\nitem: nop\n",
        ".repeat .sizeof(item)\n.endrepeat\nitem: nop\n",
        ".struct Record\nfield .res .sizeof(item)\n.endstruct\nitem: nop\n",
        ".byte .sizeof(skipped)\n.if 0\nskipped: .byte 1\n.endif\n",
    ] {
        let message = errors("6502", src);
        assert!(
            message.contains("size of") && !message.contains('\0'),
            "{src}\n{message}"
        );
    }
    for src in [
        "buf: .res .sizeof(buf)\n",
        "count=.sizeof(buf)\nbuf: .res count\n",
        "buf: .res .sizeof(other)\nother: .res .sizeof(buf)\n",
    ] {
        errors("6502", src);
    }
}

#[test]
fn scope_sizes_use_the_first_nonempty_segment() {
    check(
        "6502",
        &[
            Case {
                name: "the opening segment wins even after leaving it",
                reference: "ca65 2.19 and ld65, CODE bytes",
                src: ".proc Run\n.byte 3\n.data\n.byte 4,5,6\n.endproc\n.code\n.byte .sizeof(Run)\n",
                bytes: "03 01",
            },
            Case {
                name: "the opening segment need not be CODE",
                reference: "ca65 2.19 and ld65, CODE bytes",
                src: ".data\n.proc Group\n.code\n.byte 8,9\n.data\n.byte 1,2,3\n.code\n.byte 10,11\n.endproc\n.byte .sizeof(Group)\n",
                bytes: "08 09 0a 0b 03",
            },
            Case {
                name: "other segments exclude earlier and later bytes",
                reference: "ca65 2.19 and ld65, CODE bytes",
                src: ".data\n.byte 9\n.code\n.scope Block\n.data\n.byte 4,5,6\n.endscope\n.byte 7\n.code\n.if .sizeof(Block)\n.byte .sizeof(Block)\n.endif\n",
                bytes: "03",
            },
            Case {
                name: "zero-sized alignment and reserved storage leave CODE empty",
                reference: "ca65 2.19 and ld65, CODE bytes",
                src: ".scope Block\n.align 4,0\n.res 0\n.data\n.byte 1,2\n.rodata\n.byte 5\n.endscope\n.code\n.byte .sizeof(Block)\n",
                bytes: "01",
            },
            Case {
                name: "BSS precedes DATA in ca65's segment list",
                reference: "ca65 2.19 and ld65, CODE bytes",
                src: ".scope Block\n.data\n.byte 1,2\n.bss\n.res 5\n.endscope\n.code\n.byte .sizeof(Block)\n",
                bytes: "05",
            },
            Case {
                name: "nonzero alignment counts in the opening segment",
                reference: "ca65 2.19 and ld65, CODE bytes",
                src: ".byte 1\n.scope Jump\n.align 4,0\n.data\n.byte 2\n.endscope\n.code\n.byte .sizeof(Jump)\n",
                bytes: "01 00 00 00 03",
            },
        ],
    );
    for src in [
        ".proc Empty\n.endproc\n.byte .sizeof(Empty)\n",
        ".scope Empty\n.align 4,0\n.endscope\n.byte .sizeof(Empty)\n",
    ] {
        assert!(errors("6502", src).contains("size of `Empty` is unknown"));
    }
}
