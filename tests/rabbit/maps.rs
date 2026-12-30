//! Exercise each distinct encoding selected from the opcode maps in
//! chapter 5. Some cells are page selectors or repeat another encoding.
//! Use concrete operands so that shifts, offsets and byte order are tested.

use super::{EightBit, text_dialect};

const R: [&str; 8] = ["b", "c", "d", "e", "h", "l", "(hl)", "a"];
const ALU: [&str; 8] = [
    "add a,", "adc a,", "sub ", "sbc a,", "and ", "xor ", "or ", "cp ",
];
const SHIFT: [&str; 8] = ["rlc", "rrc", "rl", "rr", "sla", "sra", "sll", "srl"];
const PTR: [&str; 4] = ["pw", "px", "py", "pz"];
const PAIR: [&str; 4] = ["bc", "de", "ix", "iy"];
const WORD: &[u8] = &[0x34, 0x12];
const FAR: &[u8] = &[0x34, 0x12, 0x56];
const LONG: &[u8] = &[0x34, 0x12, 0x56, 0x78];
const DISP: &[u8] = &[0xfd];
const IMM: &[u8] = &[0xc0];

struct Page {
    cpu: &'static str,
    prefix: &'static [u8],
    seen: [bool; 256],
}

impl Page {
    fn new(cpu: &'static str, prefix: &'static [u8]) -> Self {
        Self {
            cpu,
            prefix,
            seen: [false; 256],
        }
    }

    #[track_caller]
    fn entry(&mut self, opcode: u8, src: impl AsRef<str>, tail: &[u8]) {
        let src = src.as_ref();
        let expected = [self.prefix, &[opcode], tail].concat();
        let got = text_dialect(self.cpu, EightBit, src);
        assert_eq!(got, expected, "{}: {src}", self.cpu);
        assert!(!self.seen[opcode as usize], "duplicate {src}");
        self.seen[opcode as usize] = true;
    }

    #[track_caller]
    fn op(&mut self, opcode: u8, src: impl AsRef<str>) {
        self.entry(opcode, src, &[]);
    }

    fn count(&self) -> usize {
        self.seen.iter().filter(|&&set| set).count()
    }
}

#[test]
fn primary_and_moved_pages() {
    for cpu in ["rcm2k", "rcm3k", "rcm4k"] {
        let native = cpu == "rcm4k";
        let mut main = Page::new(cpu, &[]);
        let mut moved = Page::new(cpu, &[0x7f]);

        for (i, r) in R.iter().enumerate() {
            let row = i as u8 * 8;
            main.op(4 + row, format!("inc {r}"));
            main.op(5 + row, format!("dec {r}"));
            main.entry(6 + row, format!("ld {r},$c0"), IMM);
            main.entry(0xc6 + row, format!("{}$c0", ALU[i]), IMM);
            for (j, s) in R.iter().enumerate() {
                let op = 0x40 + row + j as u8;
                if op == 0x76 {
                    main.op(op, "altd");
                } else {
                    let page = if native && (i < 6 && j < 6 || op == 0x7f) {
                        &mut moved
                    } else {
                        &mut main
                    };
                    page.op(op, format!("ld {r},{s}"));
                }
                let op = 0x80 + row + j as u8;
                let page = if native && !matches!(op, 0xaf | 0xb7) {
                    &mut moved
                } else {
                    &mut main
                };
                page.op(op, format!("{}{s}", ALU[i]));
            }
        }
        for (i, pair) in ["bc", "de", "hl", "sp"].iter().enumerate() {
            let row = i as u8 * 16;
            main.entry(0x01 + row, format!("ld {pair},$1234"), WORD);
            main.op(0x03 + row, format!("inc {pair}"));
            main.op(0x09 + row, format!("add hl,{pair}"));
            main.op(0x0b + row, format!("dec {pair}"));
            let stack = ["bc", "de", "hl", "af"][i];
            main.op(0xc1 + row, format!("pop {stack}"));
            main.op(0xc5 + row, format!("push {stack}"));
        }
        for (i, cc) in ["nz", "z", "nc", "c", "po", "pe", "p", "m"]
            .iter()
            .enumerate()
        {
            let row = i as u8 * 8;
            main.op(0xc0 + row, format!("ret {cc}"));
            main.entry(0xc2 + row, format!("jp {cc},$1234"), WORD);
            if i < 4 {
                main.entry(0x20 + row, format!("jr {cc},0"), &[0xfe]);
            }
        }
        for (op, src) in [
            (0x00, "nop"),
            (0x02, "ld (bc),a"),
            (0x07, "rlca"),
            (0x08, "ex af,af'"),
            (0x0a, "ld a,(bc)"),
            (0x0f, "rrca"),
            (0x12, "ld (de),a"),
            (0x17, "rla"),
            (0x1a, "ld a,(de)"),
            (0x1f, "rra"),
            (0x2f, "cpl"),
            (0x37, "scf"),
            (0x3f, "ccf"),
            (0xc9, "ret"),
            (0xcc, "bool hl"),
            (0xd3, "ioi"),
            (0xd9, "exx"),
            (0xdb, "ioe"),
            (0xdc, "and hl,de"),
            (0xe3, "ex de',hl"),
            (0xe9, "jp (hl)"),
            (0xeb, "ex de,hl"),
            (0xec, "or hl,de"),
            (0xf3, "rl de"),
            (0xf7, "mul"),
            (0xf9, "ld sp,hl"),
            (0xfb, "rr de"),
            (0xfc, "rr hl"),
        ] {
            main.op(op, src);
        }
        for v in [0x10, 0x18, 0x20, 0x28, 0x38] {
            main.op(0xc7 + v, format!("rst {v}"));
        }
        for (op, src, tail) in [
            (0x10, "djnz 0", &[0xfe][..]),
            (0x18, "jr 0", &[0xfe]),
            (0x22, "ld ($1234),hl", WORD),
            (0x27, "add sp,-3", DISP),
            (0x2a, "ld hl,($1234)", WORD),
            (0x32, "ld ($1234),a", WORD),
            (0x3a, "ld a,($1234)", WORD),
            (0xc3, "jp $1234", WORD),
            (0xc4, "ld hl,(sp+$c0)", IMM),
            (0xc7, "ljp $56,$1234", FAR),
            (0xcd, "call $1234", WORD),
            (0xcf, "lcall $56,$1234", FAR),
            (0xd4, "ld (sp+$c0),hl", IMM),
            (0xe4, "ld hl,(ix-3)", DISP),
            (0xf4, "ld (ix-3),hl", DISP),
        ] {
            main.entry(op, src, tail);
        }
        if native {
            native_page(&mut main);
            assert_eq!(main.count(), 227);
            assert_eq!(moved.count(), 99);
        } else {
            assert_eq!(main.count(), 252);
        }
    }
}

fn native_page(page: &mut Page) {
    for (op, src) in [
        (0x42, "rl hl"),
        (0x45, "sub hl,jk"),
        (0x4c, "test hl"),
        (0x4d, "neg hl"),
        (0x50, "rlc de"),
        (0x51, "rrc de"),
        (0x54, "xor hl,de"),
        (0x55, "sub hl,de"),
        (0x5b, "idet"),
        (0x60, "rlc bc"),
        (0x61, "rrc bc"),
        (0x62, "rl bc"),
        (0x63, "rr bc"),
        (0x65, "add hl,jk"),
        (0x81, "ld hl,bc"),
        (0x91, "ld bc,hl"),
        (0x97, "ld lxpc,hl"),
        (0x9f, "ld hl,lxpc"),
        (0xa1, "ld hl,de"),
        (0xa7, "mulu"),
        (0xb1, "ld de,hl"),
        (0xb3, "ex bc,hl"),
        (0xb4, "ex jkhl,bcde"),
        (0xb9, "ex jk,hl"),
        (0xbf, "clr hl"),
    ] {
        page.op(op, src);
    }
    for (op, src, tail) in [
        (0x48, "cp hl,-3", DISP),
        (0x82, "ldf ($561234),hl", FAR),
        (0x83, "ld ($1234),bcde", WORD),
        (0x84, "ld ($1234),jkhl", WORD),
        (0x87, "lljp $7856,$1234", LONG),
        (0x89, "ld ($1234),jk", WORD),
        (0x8a, "ldf ($561234),a", FAR),
        (0x8f, "llcall $7856,$1234", LONG),
        (0x92, "ldf hl,($561234)", FAR),
        (0x93, "ld bcde,($1234)", WORD),
        (0x94, "ld jkhl,($1234)", WORD),
        (0x98, "jre 0", &[0xfd, 0xff]),
        (0x99, "ld jk,($1234)", WORD),
        (0x9a, "ldf a,($561234)", FAR),
        (0xa3, "ld bcde,-3", DISP),
        (0xa4, "ld jkhl,-3", DISP),
        (0xa9, "ld jk,$1234", WORD),
    ] {
        page.entry(op, src, tail);
    }
    for (i, ptr) in PTR.iter().enumerate() {
        let row = i as u8 * 16;
        page.entry(0x85 + row, format!("ld hl,({ptr}-3)"), DISP);
        page.entry(0x86 + row, format!("ld ({ptr}-3),hl"), DISP);
        page.op(0x8b + row, format!("ld a,({ptr}+hl)"));
        page.op(0x8c + row, format!("ld ({ptr}+hl),a"));
        page.entry(0x8d + row, format!("ld a,({ptr}-3)"), DISP);
        page.entry(0x8e + row, format!("ld ({ptr}-3),a"), DISP);
    }
    for (i, cc) in ["gt", "gtu", "lt", "v"].iter().enumerate() {
        let row = i as u8 * 8;
        page.entry(0xa0 + row, format!("jr {cc},0"), &[0xfe]);
        page.entry(0xa2 + row, format!("jp {cc},$1234"), WORD);
    }
}

#[test]
fn ed_page() {
    let mut p = Page::new("rcm4k", &[0xed]);
    for (i, ptr) in PTR.iter().enumerate() {
        let row = i as u8 * 16;
        p.op(0x01 + row, format!("ld {ptr},(htr+hl)"));
        p.entry(0x03 + row, format!("ldl {ptr},(sp+$c0)"), IMM);
        p.entry(0x04 + row, format!("ld {ptr},(sp+$c0)"), IMM);
        p.entry(0x05 + row, format!("ld (sp+$c0),{ptr}"), IMM);
        p.op(0x06 + row, format!("ld hl,({ptr}+bc)"));
        p.op(0x07 + row, format!("ld ({ptr}+bc),hl"));
        for (field, r) in [(8, *ptr), (10, PAIR[i])] {
            p.entry(field + row, format!("ldf {r},($561234)"), FAR);
            p.entry(field + 1 + row, format!("ldf ($561234),{r}"), FAR);
        }
        p.entry(0x0c + row, format!("ld {ptr},$78561234"), LONG);
        p.entry(0x0d + row, format!("ldl {ptr},$1234"), WORD);
        p.op(0x0e + row, format!("convc {ptr}"));
        p.op(0x0f + row, format!("convd {ptr}"));
        p.op(0xc1 + row, format!("pop {ptr}"));
        p.op(0xc5 + row, format!("push {ptr}"));
    }
    for (i, r) in ["bc", "de", "hl", "sp"].iter().enumerate() {
        let row = i as u8 * 16;
        if i < 3 {
            p.op(0x41 + row, format!("ld {r}',de"));
            p.op(0x49 + row, format!("ld {r}',bc"));
        }
        p.op(0x42 + row, format!("sbc hl,{r}"));
        p.op(0x4a + row, format!("adc hl,{r}"));
        // LD (mn),HL and LD HL,(mn) choose the one-byte primary opcodes.
        if *r != "hl" {
            p.entry(0x43 + row, format!("ld ($1234),{r}"), WORD);
            p.entry(0x4b + row, format!("ld {r},($1234)"), WORD);
        }
    }
    for (i, cc) in ["gt", "gtu", "lt", "v", "nz", "z", "nc", "c"]
        .iter()
        .enumerate()
    {
        let row = i as u8 * 8;
        p.entry(0xa2 + row, format!("lljp {cc},$7856,$1234"), LONG);
        p.entry(0xa3 + row, format!("jre {cc},0"), &[0xfc, 0xff]);
        p.op(0xa4 + row, format!("flag {cc},hl"));
    }
    for (op, src, tail) in [
        (0x00, "cbm $c0", IMM),
        (0x10, "dwjnz 0", DISP),
        (0x65, "ldp ($1234),hl", WORD),
        (0x6d, "ldp hl,($1234)", WORD),
        (0xa5, "push $1234", WORD),
        (0xb1, "setsysp $1234", WORD),
        (0xb5, "setusrp $1234", WORD),
    ] {
        p.entry(op, src, tail);
    }
    for (op, src) in [
        (0x02, "sbox a"),
        (0x12, "ibox a"),
        (0x40, "ld htr,a"),
        (0x44, "neg"),
        (0x45, "lret"),
        (0x46, "ipset 0"),
        (0x47, "ld eir,a"),
        (0x48, "cp hl,de"),
        (0x4c, "test bc"),
        (0x4d, "reti"),
        (0x4e, "ipset 2"),
        (0x4f, "ld iir,a"),
        (0x50, "ld a,htr"),
        (0x54, "ex (sp),hl"),
        (0x55, "fsyscall"),
        (0x56, "ipset 1"),
        (0x57, "ld a,eir"),
        (0x58, "cp jkhl,bcde"),
        (0x5d, "ipres"),
        (0x5e, "ipset 3"),
        (0x5f, "ld a,iir"),
        (0x64, "ldp (hl),hl"),
        (0x66, "push su"),
        (0x67, "ld xpc,a"),
        (0x6c, "ldp hl,(hl)"),
        (0x6e, "pop su"),
        (0x6f, "setusr"),
        (0x74, "ex bc',hl"),
        (0x75, "syscall"),
        (0x76, "push ip"),
        (0x77, "ld a,xpc"),
        (0x7c, "ex jk',hl"),
        (0x7d, "sures"),
        (0x7e, "pop ip"),
        (0x7f, "rdmode"),
        (0x80, "copy"),
        (0x83, "sysret"),
        (0x88, "copyr"),
        (0x8b, "llret"),
        (0x90, "ldisr"),
        (0x98, "lddsr"),
        (0xa0, "ldi"),
        (0xa8, "ldd"),
        (0xb0, "ldir"),
        (0xb8, "lddr"),
        (0xc0, "uma"),
        (0xc6, "add jkhl,bcde"),
        (0xc8, "ums"),
        (0xd0, "lsidr"),
        (0xd6, "sub jkhl,bcde"),
        (0xd8, "lsddr"),
        (0xd9, "exp"),
        (0xe6, "and jkhl,bcde"),
        (0xea, "call (hl)"),
        (0xee, "xor jkhl,bcde"),
        (0xf0, "lsir"),
        (0xf6, "or jkhl,bcde"),
        (0xf8, "lsdr"),
        (0xfa, "llcall (jkhl)"),
        (0xfe, "ld hl,(sp+hl)"),
    ] {
        p.op(op, src);
    }
    assert_eq!(p.count(), 175);
}

#[test]
fn cb_and_indexed_cb_pages() {
    for (prefix, operands) in [
        (&[0xcb][..], &R[..]),
        (&[0xdd, 0xcb, 0xfd], &["(ix-3)"]),
        (&[0xfd, 0xcb, 0xfd], &["(iy-3)"]),
    ] {
        let mut p = Page::new("rcm4k", prefix);
        for (i, r) in operands.iter().enumerate() {
            let field = if prefix.len() == 1 { i as u8 } else { 6 };
            for (bit, shift) in SHIFT.iter().enumerate() {
                let slot = bit as u8 * 8 + field;
                if *shift != "sll" {
                    p.op(slot, format!("{shift} {r}"));
                }
                for (group, m) in [(0x40, "bit"), (0x80, "res"), (0xc0, "set")] {
                    p.op(group + slot, format!("{m} {bit},{r}"));
                }
            }
        }
        assert_eq!(p.count(), 31 * operands.len());
    }
}

#[test]
fn pointer_page() {
    let mut p = Page::new("rcm4k", &[0x6d]);
    for (i, d) in PTR.iter().enumerate() {
        for (j, s) in PTR.iter().enumerate() {
            let row = ((4 * i + j) * 16) as u8;
            for (field, r) in [(0, PAIR[i]), (8, *d)] {
                let n = row + field;
                p.entry(n, format!("ld {r},({s}-3)"), DISP);
                p.entry(n + 1, format!("ld ({s}-3),{r}"), DISP);
                p.op(n + 2, format!("ld {r},({s}+hl)"));
                p.op(n + 3, format!("ld ({s}+hl),{r}"));
            }
            for (field, offset) in [(4, "+ix"), (5, "+iy"), (6, "+de"), (7, ""), (14, "+hl")] {
                p.op(row + field, format!("ld {d},{s}{offset}"));
            }
            p.entry(row + 12, format!("ld {d},{s}-3"), DISP);
        }
    }
    // 6D 6D and 6D 7F duplicate LD L,L and LD A,A on the 7F page.
    assert_eq!(p.count(), 224);
}

#[test]
fn dd_and_fd_pages() {
    for (prefix, idx, group, half, mem) in [
        (&[0xdd], "ix", "bcde", "de", "hl"),
        (&[0xfd], "iy", "jkhl", "hl", "iy"),
    ] {
        let mut p = Page::new("rcm4k", prefix);
        for (i, r) in ["bc", "de", idx, "sp"].iter().enumerate() {
            p.op(0x09 + i as u8 * 16, format!("add {idx},{r}"));
        }
        for (i, ptr) in PTR.iter().enumerate() {
            let row = i as u8 * 16;
            p.op(row + 0x0c, format!("ld {group},({ptr}+hl)"));
            p.op(row + 0x0d, format!("ld ({ptr}+hl),{group}"));
            p.entry(row + 0x0e, format!("ld {group},({ptr}-3)"), DISP);
            p.entry(row + 0x0f, format!("ld ({ptr}-3),{group}"), DISP);
            p.op(row + 0x8c, format!("ldl {ptr},{idx}"));
            p.op(row + 0x8d, format!("ld {ptr},{group}"));
            p.op(row + 0x8f, format!("ldl {ptr},{half}"));
            p.op(row + 0xcd, format!("ld {group},{ptr}"));
        }
        for (i, r) in R.iter().enumerate() {
            if i != 6 {
                p.entry(0x46 + i as u8 * 8, format!("ld {r},({idx}-3)"), DISP);
                p.entry(0x70 + i as u8, format!("ld ({idx}-3),{r}"), DISP);
            }
            p.entry(0x86 + i as u8 * 8, format!("{}({idx}-3)", ALU[i]), DISP);
            for count in [1, 2, 4] {
                p.op(
                    0x47 + i as u8 * 16 + count,
                    format!("{} {count},{group}", SHIFT[i]),
                );
            }
        }
        for (op, addr, tail) in [
            (0x1a, "hl", &[][..]),
            (0xce, "ix-3", DISP),
            (0xde, "iy-3", DISP),
            (0xee, "sp+$c0", IMM),
            (0xfe, "sp+hl", &[]),
        ] {
            p.entry(op, format!("ld {group},({addr})"), tail);
            p.entry(op + 1, format!("ld ({addr}),{group}"), tail);
        }
        for (op, src) in [
            (0x06, format!("ld a,({idx}+a)")),
            (0x23, format!("inc {idx}")),
            (0x2b, format!("dec {idx}")),
            (0x4c, format!("test {idx}")),
            (0x4d, format!("neg {group}")),
            (0x4f, format!("rlc 8,{group}")),
            (0x5c, format!("test {group}")),
            (0x5f, format!("rrc 8,{group}")),
            (0x64, format!("ldp ({idx}),hl")),
            (0x6c, format!("ldp hl,({idx})")),
            (0x6f, format!("rlb a,{group}")),
            (0x7c, format!("ld hl,{idx}")),
            (0x7d, format!("ld {idx},hl")),
            (0x7f, format!("rrb a,{group}")),
            (0xcc, format!("bool {idx}")),
            (0xdc, format!("and {idx},de")),
            (0xe1, format!("pop {idx}")),
            (0xe3, format!("ex (sp),{idx}")),
            (0xe5, format!("push {idx}")),
            (0xe9, format!("jp ({idx})")),
            (0xea, format!("call ({idx})")),
            (0xec, format!("or {idx},de")),
            (0xf1, format!("pop {group}")),
            (0xf5, format!("push {group}")),
            (0xf9, format!("ld sp,{idx}")),
            (0xfc, format!("rr {idx}")),
        ] {
            p.op(op, src);
        }
        for (op, src, tail) in [
            (0x0a, format!("ldf {group},($561234)"), FAR),
            (0x0b, format!("ldf ($561234),{group}"), FAR),
            (0x21, format!("ld {idx},$1234"), WORD),
            (0x22, format!("ld ($1234),{idx}"), WORD),
            (0x2a, format!("ld {idx},($1234)"), WORD),
            (0x34, format!("inc ({idx}-3)"), DISP),
            (0x35, format!("dec ({idx}-3)"), DISP),
            (0x36, format!("ld ({idx}-3),$c0"), &[0xfd, 0xc0]),
            (0x65, format!("ldp ($1234),{idx}"), WORD),
            (0x6d, format!("ldp {idx},($1234)"), WORD),
            (0xc4, format!("ld {idx},(sp+$c0)"), IMM),
            (0xd4, format!("ld (sp+$c0),{idx}"), IMM),
            (0xe4, format!("ld hl,({mem}-3)"), DISP),
            (0xf4, format!("ld ({mem}-3),hl"), DISP),
        ] {
            p.entry(op, src, tail);
        }
        assert_eq!(p.count(), 132);
    }
}
