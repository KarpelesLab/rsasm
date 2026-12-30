//! Power ISA VLE encodings from GNU binutils 2.47, -a32 -mvle. NXP VLEPEM
//! additionally specifies invalid register overlaps in update instructions.
#![cfg(feature = "powerpc")]

mod common;
use common::*;

fn check(src: &str, want: &str) {
    assert_eq!(
        hex(&text_for("ppcvle", &format!("{src}\n"))).replace(' ', ""),
        want.replace(' ', "")
    );
}

#[test]
fn compact_register_banks_and_scaled_memory() {
    check(
        "se_nop
           se_add r24,r30
           se_mtar r10,r1
           se_mfar r30,r15
           se_addi 7,32
           se_li 31,127
           se_blr",
        "4400 04e8 0212 037e 21f7 4fff 0004",
    );
    check(
        "se_lwz 24,60(31)
           se_sth 7,30(24)
           se_lbz 3,15(0)
           e_stwu 1,-32(1)
           e_lwzu 3,127(4)
           e_lwz 4,-32768(1)
           e_ldmvgprw 8(1)",
        "cf8f bf78 8f30 182106e0 1864027f 50818000 18011008",
    );
}

#[test]
fn selected_halfwords_are_sign_extended_into_li20() {
    check(
        "e_li 3,0x12345
           e_li 3,-1
           e_li 3,-524288
           e_li 3,524287
           e_add2is 3,0x9876
           e_sub2i. 4,-1
           e_lis 3,65535
           e_li 3,0xffff@l
           e_li 3,65535",
        "70640b45 707f7fff 70604000 707f3fff 72639076 70048801 707fe7ff 707f7fff 707f07ff",
    );
    let asm = assemble_flat_for(
        "ppcvle",
        "x: e_lis 3,x@ha\ne_li 7,x@l\ne_add2is 3,x@h\ne_add2i. 4,x@l\n",
        0x2f002,
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "70 60 e0 03 70 fe 78 02 70 03 90 02 73 c4 88 02"
    );
}

#[test]
fn scaled_bytes_rotations_and_condition_registers() {
    check(
        "e_addi 3,4,-1
           e_addi 3,4,0xffabffff
           e_addi 3,4,0x80000000
           e_subi 3,4,0x100
           e_cmpwi cr3,4,0xab0000
           e_addi 1,2,0x10000@h",
        "186484ff 186486ab 18648380 18648400 1864aaab 18228001",
    );
    check(
        "e_rlwinm 3,4,2,0xff
           e_rlwinm 3,4,2,0xff0000ff
           e_extlwi 3,4,5,6
           e_clrlslwi 3,4,7,2
           e_crmove 3,4
           e_mcrf cr3
           e_sc 7",
        "7483163f 7483160f 74833009 7483117b 7c642382 7d800020 7c003848",
    );
    assert_eq!(
        text_for("ppc603", "rlwinm 3,4,2,0xff0000ff\n"),
        text_for("ppc603", "rlwinm 3,4,2,24,7\n")
    );
}

#[test]
fn branches_scale_byte_displacements_after_layout() {
    check(
        "start: se_nop
            se_beq done
            e_bne cr3,start
            e_bl done
            se_b start
           done: se_blr",
        "4400 e606 7a0efffc 78000007 e8fa 0004",
    );
    check(
        "se_b -256
           se_bl 254
           e_bne -32768
           e_beql 3,32766
           e_b -16777216
           e_bl 16777214",
        "e880 e97f 7a028000 7a1e7fff 79000000 78ffffff",
    );
    check(
        "se_nop\ne_b 20\nse_b 20\nadd 3,4,5\nse_blr",
        "4400 78000014 e80a 7c642a14 0004",
    );
    check("se_blr\n.p2align 3\nse_blr", "0004 4400 4400 4400 0004");
}

#[test]
fn relocations_cover_whole_instructions_at_halfword_offsets() {
    let src = "se_b target
               e_beq cr1,target
               e_bl target
               e_lis 3,x@l
               e_add2i. 3,x@l
               e_or2is 3,x@h
               e_add2is 4,x@h
               e_lis 3,x@ha
               e_add2is 4,x@ha
               e_add16i 4,0,x@sda21
               e_la 3,x@sda21@l(0)
               e_lis 3,x@sdarel@l
               e_add2i. 3,x@sdarel@l
               e_lis 3,x@sdarel@h
               e_add2is 4,x@sdarel@h
               e_lis 3,x@sdarel@ha
               e_add2is 4,x@sdarel@ha
               e_lwz 3,x@sda21(0)
               e_stw 4,x@l(1)\n";
    let asm = assemble_for("ppcvle", src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let rows: Vec<_> = asm.relocs.iter().map(|r| (r.offset, r.kind)).collect();
    let mut want = vec![(0, 216)];
    want.extend((217..=232).enumerate().map(|(i, r)| (2 + 4 * i as u64, r)));
    // VLEPIM table 2-5 reserves VLE_SDA21 for e_add16i. A normal
    // load/store is patched in place by the EABI SDA21 relocation.
    want.extend([(66, 109), (72, 4)]);
    assert_eq!(rows, want);
}

#[test]
fn profiles_and_invalid_fields_are_checked_before_encoding() {
    for arch in ["vle", "ppcvle", "powerpcvle"] {
        assert_eq!(text_for(arch, "se_nop\n"), [0x44, 0x00]);
    }
    for directive in [".arch vle", ".cpu ppcvle", ".machine \"vle\""] {
        assert_eq!(
            text_for("powerpc", &format!("{directive}\nse_blr\n")),
            [0, 4]
        );
    }
    for src in [
        "li 3,1",
        "addi 3,4,5",
        "blr",
        "nop",
        "lwz 3,4(1)",
        "beq target",
        "se_add 8,7",
        "se_mtar 7,3",
        "se_mfar 3,24",
        "se_li 24,128",
        "se_addi 3,0",
        "se_subi 3,33",
        "se_lwz 3,1(4)",
        "se_stw 3,64(4)",
        "se_lhz 24,-2(1)",
        "se_lbz 3,0(17)",
        "e_lwzu 4,128(5)",
        "e_stwu 3,0(0)",
        "e_lwzu 3,0(3)",
        "e_lbzu 3,0(0)",
        "e_lmw 24,0(27)",
        "e_lwzu 4,x(5)",
        "e_li 3,-524289",
        "e_li 3,524288",
        "e_lis 3,-1",
        "e_li 3,unknown",
        "e_sub2is 3,x@l",
        "e_addi 3,4,0x1234",
        "e_subi 3,4,0x100000000",
        "e_cmpwi cr4,3,5",
        "e_rlwinm 3,4,5,0",
        "e_rlwinm 3,4,5,0x33",
        "e_beq cr4,target",
        "se_b 1",
        "se_b 256",
        "e_b 16777216",
        "e_beq -32770",
        "e_bl target@plt",
        "se_b target\n.space 254\ntarget: se_blr",
        "se_b target\n.byte 0\ntarget: se_nop",
        "se_nop\n.machine 603\nnop",
    ] {
        errors_for("ppcvle", &format!("{src}\n"));
    }
    errors_for("powerpc", "se_add 3,4\n");
    errors_for("powerpc64", ".machine vle\nse_nop\n");
    errors_for("ppc603", "nop\n.machine vle\nse_nop\n");
}

#[test]
fn section_flags_and_apu_note_follow_actual_code() {
    let asm = assemble_for(
        "ppc603",
        "nop
        .machine push
        .machine vle
        .section .short_code,\"ax\"
        se_nop
        evaddw 1,2,3
        efsadd 1,2,3
        isel 1,2,3,4
        se_blr
        .machine pop
        .section .raw,\"axv\"
        .short 0x4400
        .text
        blr\n",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    // Big-endian ELF32 headers. Check the final object, including section
    // flags the disassembler and linker use to select VLE.
    let elf = rsasm::output::elf::build(&asm).unwrap();
    let u32at = |at| u32::from_be_bytes(elf[at..at + 4].try_into().unwrap());
    let shoff = u32at(32) as usize;
    let sec = |i: usize| shoff + i * 40;
    let names = u32at(sec(u16::from_be_bytes([elf[50], elf[51]]) as usize) + 16) as usize;
    let flags = |name: &str| {
        let n = u16::from_be_bytes([elf[48], elf[49]]) as usize;
        let at = (1..n)
            .map(sec)
            .find(|&sh| {
                let start = names + u32at(sh) as usize;
                elf[start..].starts_with(name.as_bytes()) && elf[start + name.len()] == 0
            })
            .unwrap();
        u32at(at + 8)
    };
    assert_eq!(flags(".text"), 6);
    assert_eq!(flags(".short_code"), 0x10000006);
    assert_eq!(flags(".raw"), 0x10000006);
    assert_eq!(flags(".PPC.EMB.apuinfo"), 0);
    assert_eq!(
        hex(&section(&asm, ".PPC.EMB.apuinfo")),
        "00 00 00 08 00 00 00 10 00 00 00 02 41 50 55 69 6e 66 6f 00 01 04 00 01 01 00 00 01 01 01 00 01 00 40 00 01"
    );
}
