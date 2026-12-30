//! Instruction fields from Power ISA 3.1C and approved OpenPOWER RFCs.
//! The byte vectors also agree with GNU as 2.47 under -mfuture.

#![cfg(feature = "powerpc")]

mod common;
use common::*;

fn words(cases: &[(&str, &str)]) {
    for (instruction, want) in cases {
        let got = text_for("powerpc64", &format!("{instruction}\n"));
        assert_eq!(hex(&got).replace(' ', ""), *want, "{instruction}");
        // Each word is byte-swapped independently, including a prefix.
        let mut little = got;
        for word in little.as_chunks_mut::<4>().0 {
            word.reverse();
        }
        assert_eq!(
            text_for("powerpc64le", &format!("{instruction}\n")),
            little,
            "{instruction}"
        );
    }
}

fn reject(cases: &[(&str, &str)]) {
    for (instruction, expected) in cases {
        let msg = errors_for("powerpc64", &format!("{instruction}\n"));
        assert!(
            msg.contains(expected),
            "{instruction} expected {expected}, got {msg}"
        );
    }
}

#[test]
fn mma_accumulators_and_masked_outer_products() {
    // Power ISA 3.1C, Book I §7.6.2.12. A GER writes AT and uses both
    // extension bits. PMSK has 2, 4 or 8 bits, while f64 has a two-bit YMSK.
    words(&[
        ("xxmfacc %a0", "7c000162"),
        ("xxmtacc acc3", "7d810162"),
        ("xxsetaccz 7", "7f830162"),
        ("xvi8ger4 a1,vs3,vs63", "ec83f81a"),
        ("xvf64gernp 7,62,57", "ef9ecbd6"),
        ("pmxvf64ger 3,36,49,10,3", "079000aced8489de"),
        ("pmxvi8ger4 6,55,53,11,9,12", "0790c0b9ef17a81e"),
        ("pmxvi4ger8 5,0,34,2,9,236", "0790ec29ee80111a"),
        // RFC02653 permits source registers independent of the accumulator.
        ("dmxvi8ger4 0,0,2", "ec001018"),
    ]);
    reject(&[
        ("xxmfacc 8", "0 to 7"),
        ("xxmfacc r2", "MMA accumulator"),
        ("xvi8ger4 3,12,34", "overlaps accumulator a3"),
        ("pmxvi8ger4 3,47,15,0,0,0", "overlaps accumulator a3"),
        ("xvf64ger 0,63,33", "even-numbered"),
        ("pmxvf64ger 3,36,49,10,4", "0 to 3"),
        ("pmxvi8ger4 6,55,53,11,9,16", "0 to 15"),
        ("pmxvi4ger8 5,0,34,2,9,256", "0 to 255"),
    ]);
}

#[test]
fn vsx_aes_pairs_and_galois_field_selector() {
    // RFC02657, Figures 1 and 2. M = m0 || m1 with m0 in bit 15 and
    // m1 in bit 20. LLVM 22 exchanges them for the 192- and 256-bit forms.
    words(&[
        ("xxaes128encp 2,4,6", "f0443610"),
        ("xxaes192encp 2,4,6", "f0443e10"),
        ("xxaes256encp 2,4,6", "f0453610"),
        ("xxaesencp 2,4,6,1", "f0443e10"),
        ("xxaesencp 2,4,6,2", "f0453610"),
        ("xxaesgenlkp 60,62,2", "f3a1f692"),
        ("xxaesdecp 34,36,38,1", "f0643e56"),
        ("xxgfmul128gcm 63,33,27", "f3e1ded5"),
        ("xxgfmul128xts 63,33,27", "f3e1dfd5"),
        ("xxgfmul128 63,33,27,1", "f3e1dfd5"),
    ]);
    reject(&[
        ("xxaesencp 2,4,6,3", "0 to 2"),
        ("xxaesdecp 2,5,6,1", "even-numbered"),
        ("xxaesgenlkp 60,63,0", "even-numbered"),
        ("xxgfmul128 1,2,3,2", "0 to 1"),
    ]);
}
