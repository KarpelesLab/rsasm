# RISC-V instruction sets

Select the register width with `-a riscv32` or `-a riscv64`. Use `-march` for a
particular ISA. The width in the ISA string must match the target.
A complete ISA or profile can also stand alone as the target, so
`-a rv32imac` is short for `-a riscv32 -march=rv32imac`.

```sh
rsasm -a riscv32 -march=rv32imac -o start.o start.s
rsasm -a riscv64 -march=rv64gc -o main.o main.s
```

The Rust API takes the same string through
`Options::new().with_cpu_option(CpuOption::Arch, "rv64gc")`.

With no ISA selection, rsasm keeps its original IMAFDC defaults, including
the double-float ABI. These defaults accept `fence.i` for compatibility.
Explicit ISA strings follow GNU as, so `rv64imafdc` needs an additional
`_zifencei` for this instruction. The G shorthand already includes it.

## File architecture

Before the first instruction, `.attribute arch, "rv64im"` selects the ISA
and overrides the command-line architecture. The tag may also be written
`Tag_RISCV_arch` or `5`. The assembler writes default versions, named
versions such as `i2p0`, and implied extensions in canonical order. For
example, `rv64im` becomes `rv64i2p1_m2p0_zmmul1p0` in `.riscv.attributes`.
The versions and profiles follow binutils 2.47's default ISA specification.

| Selection | Effect |
|---|---|
| I, E | Integer base. E limits integer operands and address bases to x0 through x15. |
| M, Zmmul | Zmmul enables multiplication. M also enables division and remainder. |
| A, Zaamo, Zalrsc | A includes atomic memory operations and load-reserved/store-conditional. The two subsets work independently. |
| F, D | D implies F. F implies Zicsr. |
| C, Zca | Zca enables integer compression. C additionally enables Zcd with D and Zcf with F on RV32. |
| Zcd, Zcf | Compressed floating-point loads and stores. Zcf requires RV32. |
| Zicsr, Zifencei | CSR instructions and `fence.i` respectively. I before 2.1 includes both. |
| G | I, M, A, F, D, Zicsr and Zifencei. |

The ISA parser also recognizes standard extension names and the RVI20,
RVA20, RVA22, RVA23 and RVB23 profiles listed in
[the generated table](../src/arch/riscv/isa_data.rs). For example,
`rva23u64` enables the scalar subsets required by its vector extension.
Some instruction families in the profiles, including V and Q operations,
still lack encoders. Custom vendor extensions are unsupported. Use
lowercase letters, underscores between multi-letter extensions and
`major` or `majorpminor` for an explicit version.

## Additional scalar instructions

| Extension | Operations |
|---|---|
| B | Zba address generation, Zbb basic bit manipulation and Zbs single-bit operations |
| Zbc | Carry-less multiplication, including `clmulr` |
| Zbkb, Zbkc, Zbkx | Packing, rotation, permutation and carry-less multiplication |
| Zicond | Conditional zero with `czero.eqz` and `czero.nez` |
| Zicbom, Zicboz | Cache block management and zeroing at `(reg)` |
| Zicbop | Instruction and data prefetch with a multiple-of-32 offset from −2048 to 2016 |
| Zihintpause, Zihintntl | `pause` and non-temporal locality hints |
| Zawrs | `wrs.nto` and `wrs.sto` |
| Zabha, Zacas | Byte and halfword atomics, compare-and-swap, and their ordering suffixes |
| Zalasr | Load-acquire and store-release with a zero displacement |
| Zilsd | RV32 integer register-pair loads and stores with `ld` and `sd` |

The widening pseudo-instructions `sext.b`, `sext.h`, `zext.h` and `zext.w`
use a single instruction when available. Otherwise they expand to shifts.
Zilsd register pairs, RV32 `amocas.d` and RV64 `amocas.q` require even
register numbers. The byte and halfword forms of compare-and-swap require
both Zabha and Zacas.

## Control and status registers

CSR operands accept numbers from 0 to 4095 or [named registers and
aliases](../src/arch/riscv/csr_data.rs). Use `frcsr`, `frrm` or `frflags`
to read the floating-point controls. `fscsr`, `fsrm` and `fsflags` write
from an integer register. `fsrmi` and `fsflagsi` take five-bit immediates.
An optional first operand on a write receives the old value.

Use `-mcsr-check` or `.option csr-check` for warnings about register width,
required extensions, the privileged specification and writes to read-only
CSRs. `-mno-csr-check` and `.option no-csr-check` turn them off. The default
is off. The Rust API uses `TargetFlag::CsrCheck(bool)`. Push and pop save
this option alongside the ISA.

The default privileged specification is 1.11. Set the version before the
first instruction with `.attribute priv_spec, 1` and
`.attribute priv_spec_minor, 13` for version 1.13. The supported versions
are 1.9.1 and 1.10 through 1.13. Version 1.9.1 also needs
`.attribute priv_spec_revision, 1`.

## Compressed instructions

With C or Zca, rsasm automatically uses 16-bit encodings when possible.
Explicit `c.` spellings such as `c.lwsp a0,4(sp)`, `c.addi a0,-1` and
`c.jr ra` require operands that fit their form. Branches and jumps
participate in relaxation, so a distant target can still require a wider
encoding. `c.jal` is RV32-only. RV64 uses its encoding for `c.addiw`.

- Zcb adds byte and halfword transfers, `c.not`, extension operations and
  `c.mul`. The multiply needs Zmmul. Sign extension and `c.zext.h` need
  Zbb, and `c.zext.w` needs RV64 with Zba.
- Zclsd supplies compressed register-pair loads and stores on RV32.
- Zcmp supplies `cm.push`, `cm.pop`, `cm.popret`, `cm.popretz` and paired
  moves. Save `{ra}`, `{ra,s0}` or a range from s0 through s1–s9 or s11.
  The encoding for a list ending at s11 also includes s10. The stack
  adjustment is the register space rounded up to 16 bytes, plus 0, 16,
  32 or 48 bytes. Negate it on a push.
- Zcmt supplies `cm.jt` for jump-table indices 0 through 31 and `cm.jalt`
  for indices 32 through 255. Zcmp and Zcmt reuse encodings from Zcd
  and cannot be combined with it.
- Zcmop supplies `c.mop.1` through `c.mop.15` at odd indices. With Zicfiss
  it also provides `c.sspush ra` and `c.sspopchk t0`.

## Local changes

`.option arch` changes the instructions accepted from that point on.
The file architecture stays the same. Use a complete ISA or a comma-separated
list of extensions to enable or disable.

```asm
.attribute arch, "rv64i"
.option push
.option arch, +m, +c
mul a0, a1, a2
ret                      # compressed
.option pop
ret                      # four bytes again
```

`.option push` saves the ISA, compression, position-independent addressing
and linker relaxation settings. Nest as needed and restore the previous
settings with `.option pop`. An error anywhere in an extension list
leaves the whole selection unchanged.

The minus form follows LLVM 22. GNU as 2.47 diagnoses it as deprecated.
Removing an extension preserves its implied subsets. For example,
`.option arch, -m` disables division but leaves Zmmul available. To
remove both, use `.option arch, -m, -zmmul`. Removing a subset still
required by another extension is an error. Use `.option norvc` to
disable every compressed subset and `.option rvc` to enable C.

## Object conventions

The command-line ISA determines the starting alignment of `.text`,
two bytes with compressed instructions and four otherwise. Enabling
compression or Ztso anywhere sets the corresponding file flag, even
inside a push/pop pair. GNU as can pad a mixed-width section at its end.
rsasm follows LLVM's section length for these cases. Use `.balign` to
request a specific boundary.

GNU as infers the floating-point ABI from the final ISA when no ABI option
is supplied. rsasm follows that choice, using the double-float ABI with D,
the quad-float ABI with Q and the soft-float ABI otherwise. Use a matching
`.option pop` for local ISA changes when mixing floating-point code.
See [target metadata and relaxation](architectures.md#target-metadata-and-relaxation)
for relocation behavior.
