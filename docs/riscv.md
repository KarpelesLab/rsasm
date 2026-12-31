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
| F, D, Q | Q implies D. D implies F. F implies Zicsr. |
| V | Vector extension 1.0, including Zve64d and Zvl128b. |
| C, Zca | Zca enables integer compression. C additionally enables Zcd with D and Zcf with F on RV32. |
| Zcd, Zcf | Compressed floating-point loads and stores. Zcf requires RV32. |
| Zicsr, Zifencei | CSR instructions and `fence.i` respectively. I before 2.1 includes both. |
| G | I, M, A, F, D, Zicsr and Zifencei. |

The ISA parser also recognizes standard extension names and the RVI20,
RVA20, RVA22, RVA23 and RVB23 profiles listed in
[the generated table](../src/arch/riscv/isa_data.rs). For example,
`rva23u64` enables V and its scalar dependencies.
An ISA profile selects instruction sets and their implied dependencies.
Custom vendor extensions are unsupported. Use lowercase
letters, underscores between multi-letter extensions and
`major` or `majorpminor` for an explicit version.

## Explicit instruction encodings

Use `.insn` to write an instruction given its encoding. The assembler
tracks it as code for source line tables, relocation and alignment.

```asm
.insn r OP, 0, 0, a0, a1, a2
.insn i OP_IMM, 0, a0, a0, 1
.insn s STORE, 2, a0, %lo(value)(a1)
.insn ci C1, 0, a0, 4
.insn 4, 0x00000013
```

| Format | Fields after the name |
|---|---|
| `r` | opcode, funct3, funct7, rd, rs1, rs2 |
| `r4` or `r` with four registers | opcode, funct3, funct2, rd, rs1, rs2, rs3 |
| `i` | opcode, funct3, rd, rs1, immediate or opcode, funct3, rd, offset(rs1) |
| `s` | opcode, funct3, rs2, offset(rs1) |
| `b`, `sb` | opcode, funct3, rs1, rs2, target |
| `u` | opcode, rd, immediate |
| `j`, `uj` | opcode, rd, target |

The opcode may be numeric or an uppercase GNU opcode name such as
`OP_IMM`, `LOAD`, `BRANCH`, `OP_V` or `CUSTOM_0`. These formats use
32-bit words even when the ordinary mnemonic could compress. As with
LLVM, use a numeric instruction for an encoding longer than four bytes.

With Zca, the compressed formats are `cr`, `ci`, `ciw`, `css`, `cl`,
`cs`, `ca`, `cb` and `cj`. Their first operand selects quadrant `C0`,
`C1` or `C2`. Compact register fields take register numbers 8 through
15. The `cl` and `cs` offsets are unsigned five-bit fields. Branches
and jumps to labels use the ordinary relocation and range checks.

For a numeric instruction write `.insn value` or `.insn length, value`.
The length in bytes must match the low bits of the instruction. Raw
literals can occupy 2 through 22 bytes, in steps of two. For example,
`.insn 10, 0x8000000000000000007f` emits an 80-bit instruction.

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
| H | Hypervisor guest memory transfers (`hlv`, `hlvx`, `hsv`) and translation fences |
| Svinval | `sinval.vma`, `hinval.vvma`, `hinval.gvma`, `sfence.w.inval` and `sfence.inval.ir` |
| Smrnmi, Smctr, Ssctr | `mnret` requires Smrnmi. Either Smctr or Ssctr provides `sctrclr`. |
| Zimop | `mop.r.0` through `mop.r.31` and `mop.rr.0` through `mop.rr.7` |
| Zicfilp, Zicfiss | Landing pads and shadow stacks |
| Zkne, Zknd, Zknh, Zksed, Zksh | Scalar AES, SHA-2, SM4 and SM3 instructions |

The widening pseudo-instructions `sext.b`, `sext.h`, `zext.h` and `zext.w`
use a single instruction when available. Otherwise they expand to shifts.
Zilsd register pairs, RV32 `amocas.d` and RV64 `amocas.q` require even
register numbers. The byte and halfword forms of compare-and-swap require
both Zabha and Zacas.

Guest loads and stores use `(rs1)` or `0(rs1)`. An omitted register
of `sfence.vma`, `hfence.vvma` or `hfence.gvma` defaults to x0.
The invalidation forms require both registers. GNU as's legacy
`uret` and `hret` spellings are also available.

With Zicfilp, `lpad` takes an unsigned 20-bit label or a high relocation.
The `tail` pseudo-instruction uses t2 so that t1 can hold the expected
label. Zicfiss enables `ssrdp`, `sspush`, `sspopchk` and `ssamoswap.w`
(`ssamoswap.d` on RV64 as well). Push and pop-check accept ra or t0.
With Zcmop and compression enabled, `sspush ra` and `sspopchk t0` use
their 16-bit forms.

Scalar AES uses the RV32 or RV64 instructions appropriate to XLEN.
Zkne and Zknd both provide `aes64ks1i` and `aes64ks2`. The round
number in `aes64ks1i` ranges from 0 through 10. The byte index of an
RV32 AES or SM4 instruction ranges from 0 through 3.

## Floating-point instructions

F, D and Q select single, double and quad precision. Zfhmin adds
half-precision memory transfers, moves to and from integer registers
and conversions to and from other supported formats. Zfh adds half
arithmetic, fused operations and comparisons. Zfbfmin supports
`fcvt.bf16.s` and `fcvt.s.bf16`. A symbolic FP load or store takes an
integer scratch register other than x0, as in `flh fa0, value, t0`.

Arithmetic with a rounding mode defaults to `dyn`. An explicit last
operand may be `rne`, `rtz`, `rdn`, `rup`, `rmm` or `dyn`. Exact conversions
such as `fcvt.d.s` default to `rne`. rsasm also accepts LLVM's explicit
rounding operands for these conversions.

Zfa adds `fli`, rounding, quiet comparisons, additional minimum and
maximum operations and pair transfers. Use a decimal or hexadecimal
floating-point literal from the [FLI table](../src/arch/riscv/float.rs)
or one of `min`, `inf` and `nan`. `fli.h` requires Zfa with Zfh or Zvfh.
`fcvtmod.w.d` requires an explicit `rtz`.

```asm
.option push
.option arch, rv64id_zfa_zfh
fli.h fa0, 0x1.4p-2
fcvt.d.h fa1, fa0
fround.d fa2, fa1, rne
fcvtmod.w.d a0, fa2, rtz
.option pop
```

Zfinx switches floating-point arithmetic to the integer register file.
It excludes F and its dependents. Zdinx, Zhinxmin and Zhinx provide
the corresponding double and half forms. Use integer loads and stores
with these extensions. On RV32 only double-precision operands need
even register numbers, so `fcvt.d.s a0, a1` is valid. GNU's Zqinx
spelling is also recognized for quad operations in integer registers.

## Vector instructions

Use `rv64gcv` or `rv32gcv` for V 1.0. The embedded subsets also work on
their own. Zve32x provides integer vector instructions, Zve32f adds vector
floating point and Zve64x adds 64-bit element transfers. Zve64f and
Zve64d combine these capabilities. Both RV32 and RV64 accept 64-bit
data transfers with Zve64x. A 64-bit index requires RV64.

```asm
.option push
.option arch, +v
vsetvli t0, a2, e32, m1, ta, ma
vle32.v v4, (a0)
vmslt.vi v0, v4, 0
vneg.v v4, v4, v0.t
vse32.v v4, (a1)
.option pop
```

- `vsetvli` and `vsetivli` accept a numeric vtype or symbolic fields in
  SEW, LMUL, tail policy, mask policy order. Omitted fields use the GNU
  defaults `e8,m1,tu,mu`. The immediate AVL in `vsetivli` is 0 through 31.
- Use `v0` through `v31` for vector operands. The final `v0.t` enables
  masking. Carry and merge instructions take a bare `v0` instead.
  A masked `vmsge.vx` or `vmsgeu.vx` can take a temporary register after
  `v0.t`. It must differ from both the destination and v0, and is required
  if the destination is v0.
- Unit-stride, strided, indexed, segment, fault-only-first and whole-register
  memory operations use `(reg)` or `0(reg)`. The assembler checks whole-group
  alignment, segment bounds and overlaps that can be determined without
  executing the program. It cannot infer the current SEW, LMUL or VLEN
  from surrounding instructions.
- Additional extensions include Zvbb, Zvbc, Zvkb, the Zvkn and Zvks
  families, Zvkg, Zvfbfmin and Zvfbfwma. The
  [encoding table](../src/arch/riscv/vector/table.rs) lists the extension
  choices for each mnemonic, including GNU 2.47 dot-product forms.

## Control and status registers

CSR operands accept numbers from 0 to 4095 or [named registers and
aliases](../src/arch/riscv/csr_data.rs). Use `frcsr`, `frrm` or `frflags`
to read the floating-point controls. `fscsr`, `fsrm` and `fsflags` write
from an integer register. `fsrmi` and `fsflagsi` take five-bit immediates.
An optional first operand on a write receives the old value. Older
source can use `frsr` and `fssr` in place of `frcsr` and `fscsr`.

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
