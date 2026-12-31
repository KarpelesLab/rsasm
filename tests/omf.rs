//! Record layout from TIS Portable Formats 1.1, Relocatable Object Module Format.
#![cfg(feature = "x86")]
use rsasm::{
    arch,
    assembler::{Assembler, Options},
    lexer::Dialect,
    output::{Format, omf},
};

fn object(cpu: &str, dialect: Dialect, src: &str) -> Result<Vec<u8>, String> {
    let opts = Options::new()
        .with_dialect(dialect)
        .with_format(Format::Omf);
    let mut asm = Assembler::new(arch::lookup(cpu).unwrap(), opts);
    asm.assemble_str("test.asm", src);
    if !asm.finish() {
        return Err(asm.diags.render(&asm.sm, false));
    }
    omf::build(&asm).map_err(|e| e.to_string())
}

fn records(data: &[u8]) -> Vec<(u8, &[u8])> {
    let mut r = Vec::new();
    let mut remaining = data;
    while !remaining.is_empty() {
        let size = 3 + usize::from(u16::from_le_bytes([remaining[1], remaining[2]]));
        assert!((4..=1024).contains(&size));
        let (rec, rest) = remaining.split_at(size);
        assert_eq!(rec.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0);
        r.push((rec[0], &rec[3..size - 1]));
        remaining = rest;
    }
    assert_eq!(r[0], (0x80, &b"\x08test.asm"[..]));
    assert!(matches!(r.last().unwrap().0, 0x8a | 0x8b));
    r
}

fn assemble(src: &str) -> Vec<u8> {
    object("i8086", Dialect::Nasm, src).unwrap()
}

#[test]
fn grouped_address_and_segment_have_distinct_frames() {
    let bytes = assemble(
        "segment text class=CODE use16 align=16\ngroup DGROUP data stack\nextern sub1\nglobal start\nnop\n..start:\nstart: mov ax,DGROUP\nmov dx,msg\nmov bx,seg msg\nmov cx,data\ncall sub1\nsegment data\ndb 9\nmsg dw msg wrt data,seg sub1\nsegment stack stack\nresb 1024\n",
    );
    let r = records(&bytes);
    assert_eq!(r[2], (0x98, &[0x68, 16, 0, 2, 3, 1][..]));
    assert_eq!(r[4], (0x98, &[0x34, 0, 4, 5, 1, 1][..]));
    assert_eq!(r[5], (0x9a, &[6, 255, 2, 255, 3][..]));
    assert!(r.contains(&(0x90, &b"\0\x01\x05start\x01\0\0"[..])));
    assert_eq!(
        r[r.len() - 5],
        (
            0xa0,
            &[
                1, 0, 0, 0x90, 0xb8, 0, 0, 0xba, 1, 0, 0xbb, 0, 0, 0xb9, 0, 0, 0xe8, 0, 0
            ][..]
        )
    );
    assert_eq!(
        r[r.len() - 4],
        (
            0x9c,
            &[
                0xc8, 2, 0x55, 1, 0xc4, 5, 0x14, 1, 2, 0xc8, 8, 0x55, 1, 0xc8, 11, 0x54, 2, 0x84,
                14, 0x56, 1
            ][..]
        )
    );
    assert_eq!(
        r[r.len() - 2],
        (0x9c, &[0xc4, 1, 4, 2, 2, 0xc8, 3, 0x56, 1][..])
    );
    assert_eq!(r[r.len() - 1], (0x8a, &[0xc1, 0x50, 1, 1, 0][..]));
}

#[test]
fn mixed_widths_far_targets_and_relative_data() {
    let bytes = assemble(
        "segment text use16\nextern fn\ncall far fn\nsegment wide use32\n..start:\nmov eax,addr\ncall fn\ndd fn+4\nsegment text\ndw fn-$\nmov ax,[addr+si wrt data]\nsegment data\naddr db 1\n",
    );
    let r = records(&bytes);
    assert!(r.contains(&(0x99, &[0x29, 14, 0, 0, 0, 3, 1, 1][..])));
    assert!(r.contains(&(
        0xa0,
        &[1, 0, 0, 0x9a, 0, 0, 0, 0, 2, 0, 0x8b, 0x84, 0, 0][..]
    )));
    assert!(r.contains(&(
        0x9c,
        &[
            0xc4, 1, 0x56, 1, 0xc8, 3, 0x56, 1, 0x84, 5, 0x56, 1, 0xc4, 9, 4, 3, 3
        ][..]
    )));
    assert!(r.contains(&(
        0x9d,
        &[0xe4, 1, 0x54, 3, 0xa4, 6, 0x56, 1, 0xe4, 10, 0x56, 1][..]
    )));
    assert_eq!(r.last().unwrap().0, 0x8b);
}

#[test]
fn sparse_reservations_and_full_segment() {
    let bytes = assemble("segment a\nresb 65536\nsegment b\ndb 1\nresw 20\ndb 2\n");
    let r = records(&bytes);
    assert_eq!(r[2], (0x98, &[0x2a, 0, 0, 2, 1, 1][..]));
    assert_eq!(r[4], (0xa0, &[2, 0, 0, 1][..]));
    assert_eq!(r[5], (0xa0, &[2, 41, 0, 2][..]));
    assert_eq!(r.len(), 7);
    let bytes = object(
        "i386",
        Dialect::Nasm,
        "segment huge\nresb 0x90000000\ndd 1\n",
    )
    .unwrap();
    assert!(records(&bytes).contains(&(0xa1, &[1, 0, 0, 0, 0x90, 1, 0, 0, 0][..])));
}

#[test]
fn records_split_between_fields_and_use_two_byte_indices() {
    let mut src = String::from("segment text\ntimes 1016 db 1\n");
    for i in 1..=180 {
        src.push_str(&format!("extern func{i}\ndw func{i}\n"));
    }
    src.push_str("times 900 dw func180\n");
    let bytes = assemble(&src);
    let r = records(&bytes);
    let mut seen = 0;
    let mut offset = 0;
    for (i, &(kind, body)) in r.iter().enumerate() {
        if kind == 0xa0 {
            assert_eq!(usize::from(u16::from_le_bytes([body[1], body[2]])), offset);
            offset += body.len() - 3;
        } else if kind == 0x9c {
            assert_eq!(r[i - 1].0, 0xa0);
            let mut f = body;
            while !f.is_empty() {
                let loc = u16::from_be_bytes([f[0], f[1]]);
                assert_eq!(loc >> 10, 0x31);
                assert!(usize::from(loc & 1023) + 2 <= r[i - 1].1.len() - 3);
                assert_eq!(f[2], 0x56);
                seen += 1;
                let id = seen.min(180);
                if id < 128 {
                    assert_eq!(f[3], id as u8);
                    f = &f[4..];
                } else {
                    assert_eq!(u16::from_be_bytes([f[3], f[4]]), 0x8000 | id);
                    f = &f[5..];
                }
            }
        }
    }
    assert_eq!((seen, offset), (1080, 3176));
}

#[test]
fn commons_share_the_external_name_space() {
    let bytes = assemble("segment text\ncommon a 128:near\ncommon b 129:far\nextern f\ndw a,b,f\n");
    let r = records(&bytes);
    assert!(r.contains(&(0xb0, &[1, b'a', 0, 0x62, 128][..])));
    assert!(r.contains(&(0xb0, &[1, b'b', 0, 0x61, 0x81, 129, 0, 1][..])));
    assert!(r.contains(&(
        0x9c,
        &[0xc4, 0, 0x56, 1, 0xc4, 2, 0x56, 2, 0xc4, 4, 0x56, 3][..]
    )));
}

#[test]
fn gas32_offset_public_and_external() {
    let bytes = object(
        "i386",
        Dialect::Gas,
        ".text\n.globl f\nf: call g\n.long f+2\n",
    )
    .unwrap();
    let r = records(&bytes);
    assert!(r.contains(&(0xa1, &[1, 0, 0, 0, 0, 0xe8, 0, 0, 0, 0, 2, 0, 0, 0][..])));
    assert!(r.contains(&(0x9d, &[0xa4, 1, 0x56, 1, 0xe4, 5, 0x54, 1][..])));
}

#[test]
fn reject_unrepresentable_objects() {
    for src in [
        "segment text\nresb 65537",
        "segment text use64",
        "bits 64",
        "segment text align=8",
        "segment text absolute=-1",
        "segment text absolute=65536",
        "segment text absolute=0 align=1",
        "segment text align=16 absolute=256",
        "segment text absolute=0\nsegment text align=1",
        "segment text absolute=1\nsegment text absolute=2",
        "segment text overlay=a\nsegment text overlay=b",
        "segment text overlay=a overlay=b",
        "segment text absolute=0xffff\ndw text+1",
        "segment huge use32\nresb 0x100000001",
        "segment text use32\nsegment text use16",
        "group g missing",
        "segment x\ngroup g x x",
        "group g x\ngroup h x\nsegment x",
        "segment text\ndw missing",
        "mov ax,seg 5",
        "dw seg 1",
        "extern f\ndd seg f",
        "extern f\ndw f+65536",
        "extern f\ndq f",
        "extern f\ndw f wrt missing",
        "extern f\ndw f wrt ..plt",
        "extern f\nmov ax,f wrt ..got",
        "extern f\ndw seg seg f",
        "segment text\ntext: ret",
    ] {
        assert!(
            object("i8086", Dialect::Nasm, src).is_err(),
            "accepted {src}"
        );
    }
    assert!(object("x86-64", Dialect::Gas, "ret").is_err());
}

#[test]
fn absolute_frames_and_overlay_names_survive_reopening() {
    let bytes = assemble(
        "segment code\ndw video,seg label,label\nsegment video absolute=(0xb000 + 0x800) class=DATA overlay='VRAM'\nresb 16\nsegment video\nlabel resw 1\n",
    );
    let r = records(&bytes);
    assert_eq!(r[1], (0x96, &b"\0\x04code\x05video\x04DATA\x04VRAM"[..]));
    assert_eq!(r[3], (0x98, &[8, 0, 0xb8, 0, 18, 0, 3, 4, 5][..]));
    assert_eq!(r[4], (0xa0, &[1, 0, 0, 0, 0xb8, 0, 0xb8, 16, 0][..]));
    assert_eq!(r[5], (0x9c, &[0xc4, 4, 0x54, 2][..]));
    let wide = assemble("segment table use32 absolute=0 private overlay=table\nresw 5");
    assert_eq!(
        records(&wide)[2],
        (0x99, &[1, 0, 0, 0, 10, 0, 0, 0, 2, 1, 2][..])
    );
}

#[test]
fn exactly_four_gib_uses_the_big_bit_and_no_initialized_data() {
    let bytes = assemble("segment huge use32\nresb 0x100000000");
    assert_eq!(
        bytes,
        assemble("segment huge use32\ntimes n resw 8\nn equ 1<<28")
    );
    let r = records(&bytes);
    assert_eq!(r[2], (0x99, &[0x2b, 0, 0, 0, 0, 2, 1, 1][..]));
    assert_eq!(r.len(), 4);
}

fn debug_object(first: &str, second: Option<&str>) -> Result<Vec<u8>, String> {
    let opts = Options::new()
        .with_dialect(Dialect::Nasm)
        .with_format(Format::Omf)
        .with_debug_source(true);
    let mut asm = Assembler::new(arch::lookup("i8086").unwrap(), opts);
    asm.assemble_str("test.asm", first);
    if let Some(src) = second {
        asm.assemble_str("more.asm", src);
    }
    if !asm.finish() {
        return Err(asm.diags.render(&asm.sm, false));
    }
    omf::build(&asm).map_err(|e| e.to_string())
}

#[test]
fn line_numbers_follow_relaxation_macro_sites_and_source_changes() {
    let bytes = debug_object(
        "%define N 3\n%macro plus 1\nadd ax,%1\n%endmacro\nsegment code\ngroup GROUP1 code\n..start:\njmp end\nplus N\ntimes 2 nop\nend: ret\nsegment big use32\nresb 0x10000\nnop\n",
        Some("segment code\nxor bx,bx\n"),
    ).unwrap();
    let r = records(&bytes);
    assert_eq!(r[1], (0x88, &b"\0\xa1\x01CV"[..]));
    let lines: Vec<_> = r
        .into_iter()
        .skip(1)
        .filter(|r| matches!(r.0, 0x80 | 0x94 | 0x95))
        .collect();
    assert_eq!(
        lines,
        [
            (
                0x94,
                &[1, 1, 8, 0, 0, 0, 9, 0, 2, 0, 10, 0, 5, 0, 11, 0, 7, 0][..]
            ),
            (0x80, &b"\x08more.asm"[..]),
            (0x94, &[1, 1, 2, 0, 8, 0][..]),
            (0x80, &b"\x08test.asm"[..]),
            (0x95, &[0, 2, 14, 0, 0, 0, 1, 0][..]),
        ]
    );
}

#[test]
fn linnum_blocks_preserve_whole_pairs_and_enforce_debugger_limits() {
    let bytes = debug_object(&"nop\n".repeat(500), None).unwrap();
    let mut n = 0u16;
    for (kind, body) in records(&bytes) {
        if kind != 0x94 {
            continue;
        }
        assert_eq!(&body[..2], &[0, 1]);
        assert_eq!((body.len() - 2) % 4, 0);
        for entry in body[2..].as_chunks::<4>().0 {
            assert_eq!(&entry[0..2], &(n + 1).to_le_bytes());
            assert_eq!(&entry[2..4], &n.to_le_bytes());
            n += 1;
        }
    }
    assert_eq!(n, 500);
    assert!(
        debug_object(&format!("{}ret", "\n".repeat(32767)), None)
            .unwrap_err()
            .contains("32767")
    );
}

#[test]
fn dll_names_ordinals_and_callgate_flags() {
    let obj = assemble(
        "extern a,b,c\nimport a x.dll\nimport b y.dll func\nimport c 'my-lib' 0x1234\nglobal f,g\nexport f\nexport g Func nodata parm=23 resident 257\nf: ret\ng: retf\n",
    );
    let r = records(&obj);
    assert!(r.contains(&(0x88, &b"\xc0\xa0\x01\0\x01a\x05x.dll\0"[..])));
    assert!(r.contains(&(0x88, &b"\xc0\xa0\x01\0\x01b\x05y.dll\x04func"[..])));
    assert!(r.contains(&(0x88, &b"\xc0\xa0\x01\x01\x01c\x06my-lib\x34\x12"[..])));
    assert!(r.contains(&(0x88, &b"\xc0\xa0\x02\0\x01f\0"[..])));
    assert!(r.contains(&(0x88, &b"\xc0\xa0\x02\xf7\x04Func\x01g\x01\x01"[..])));
    assert_eq!(r.iter().filter(|r| r.0 == 0x8c).count(), 3);
}

#[test]
fn dll_symbols_need_the_right_binding_and_distinct_entries() {
    for src in [
        "import f lib",
        "extern f\nimport f lib 0",
        "extern f\nimport f lib 65536",
        "extern f\nimport f lib\nimport f lib",
        "extern f\nimport f lib\nf: ret",
        "export f\nf: ret",
        "extern f\nexport f",
        "global f\nexport f name 0\nf: ret",
        "global f\nexport f name parm=32\nf: ret",
        "global f\nexport f name parm=0 parm=0\nf: ret",
        "global f\nexport f name 1 2\nf: ret",
        "global f,g\nexport f a 1\nexport g b 1\nf: ret\ng: ret",
        "global f,g\nexport f a\nexport g a\nf: ret\ng: ret",
    ] {
        assert!(
            object("i8086", Dialect::Nasm, src).is_err(),
            "accepted {src}"
        );
    }
}
