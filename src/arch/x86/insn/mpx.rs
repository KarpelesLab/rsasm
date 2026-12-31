//! Intel Memory Protection Extensions (Intel SDM Vol. 2A, BNDCL–BNDSTX).
//! Bounds checks take a mode-sized GPR or an effective address. BNDMOV
//! transfers both bounds, while BNDLDX and BNDSTX give the SIB index a
//! special meaning. The latter address checks live in the encoder.

use super::{ModRm, NO64, ONLY64, Op, Tbl, Vk, add, d};

pub fn install(t: &mut Tbl) {
    let bnd = Op::V(Vk::Bnd);
    let pair = Op::Vm(Vk::Bnd, 0);
    let address = Op::M(0);
    let row = |ops, op, pp| d(ops, &[0x0f, op], ModRm::Reg, 0).pfx(pp);
    add(
        t,
        "bndmov",
        vec![
            row(vec![bnd, pair], 0x1a, 0x66),
            row(vec![pair, bnd], 0x1b, 0x66),
        ],
    );
    add(t, "bndmk", vec![row(vec![bnd, address], 0x1b, 0xf3)]);
    add(t, "bndldx", vec![row(vec![bnd, address], 0x1a, 0)]);
    add(t, "bndstx", vec![row(vec![address, bnd], 0x1b, 0)]);
    for (name, op, pp) in [
        ("bndcl", 0x1a, 0xf3),
        ("bndcu", 0x1a, 0xf2),
        ("bndcn", 0x1b, 0xf2),
    ] {
        add(
            t,
            name,
            vec![
                row(vec![bnd, Op::GprRm(4)], op, pp).flags(NO64),
                row(vec![bnd, Op::GprRm(8)], op, pp).flags(ONLY64),
                row(vec![bnd, address], op, pp),
            ],
        );
    }
}
