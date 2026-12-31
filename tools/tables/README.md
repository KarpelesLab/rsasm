# Generated instruction tables

Several backends have tables no one wrote: they are derived from a reference
and checked against it.

- `arm.py` reads the five instruction tables in binutils'
  `opcodes/arm-dis.c` -- A32, 16-bit Thumb, 32-bit Thumb, coprocessor and
  NEON -- and writes `src/arch/arm/table.rs`. Every row is accounted for: it
  becomes a form, a hand-written encoder owns its mnemonic, it is a spelling
  only the disassembler prints, or its architecture is out of scope; a row
  that is none of those is an error. `tools/tables/arm.py audit` prints one
  line per row saying which. What the disassembler's table does not say --
  which registers an operand may hold, and the element sizes a NEON type
  has -- comes from the operand kinds of gas's own `insns[]` in
  `gas/config/tc-arm.c`, or is written out in the script with the reason.
  It also writes `src/arch/arm/cpu_data.rs`, the feature model: the bit
  numbering and the architecture, CPU, unit and extension sets of
  `include/opcode/arm.h` and the option tables of `tc-arm.c`, and what each
  instruction needs -- `insns[]`'s own variant for the mnemonic, and the
  `arm-dis.c` row's for the unit a vector form names, which is what tells
  the NEON `vadd.i32 q0, q1, q2` from the VFP `vadd.f32 s0, s1, s2`.
- `arm-mve.py` obtains the encodings of MVE vector operations from GNU as.
  Each typed operand pattern has two examples. Both must encode with the
  same fixed bits and the register fields from the architectural diagrams.
  Use `corpus` to print the Thumb source for these examples. After building
  `rsasm` with ARM enabled, use `upstream` to compare the `.text` bytes of
  the positive binutils MVE tests. Set `BINUTILS` to the unpacked source
  tree and `RSASM` to the binary path if they are outside the usual build
  directories.
- `arm-attrs.py` measures what `.arch`, `.cpu`, `.fpu`, `.arch_extension`,
  `.object_arch` and `.eabi_attribute` put in `.ARM.attributes`, by
  assembling the directive with `arm-none-eabi-as` under the command line
  `tools/xas-diff` uses, and writes `src/arch/arm/attr_data.rs`. The names
  come from binutils' own tables in `gas/config/tc-arm.c`. A CPU with one
  unit, and a CPU with one extension, are reproduced exactly, and the script
  assembles all 6,800 of the first and 1,600 of the second to prove it
  before it writes anything.
- `riscv-isa.py` reads extension versions, implications, canonical order
  and profile strings from binutils' `bfd/elfxx-riscv.c`. Run
  `tools/tables/riscv-isa.py check` to check `src/arch/riscv/isa_data.rs`
  or use `table` to regenerate it. Set `BINUTILS` to the unpacked sources.
  With a RISC-V build, `upstream` compares all standard extensions and
  profiles with GNU as, including the ELF flags and attributes.
- `riscv-scalar.py` assembles three operand sets per RISC-V scalar
  extension form with GNU as and checks the register and immediate fields.
  `upstream` additionally compares these forms, alternative extension
  names, aliases and atomic ordering suffixes with the built rsasm.
  Set `BINUTILS` to run the upstream H, Svinval, Smrnmi, Smctr, Ssctr,
  Zicfilp, Zicfiss, Zimop, scalar Zk and `.insn` assembly tests as well.
- `riscv-float.py` generates the scalar FP rows in `riscv/insn.rs`.
  It combines the GNU operand patterns for explicit and default rounding
  and supplies LLVM's reversed quiet comparisons. Run `upstream` to
  compare the GNU FP, Zfa, Zfbfmin and integer-register FP tests.
- `riscv-vector.py` reads the fixed vector encodings, operand fields and
  extension classes from binutils 2.47. Use `upstream` with a RISC-V
  build to compare the GNU vector and Zv tests on both widths. The
  tests with 64-bit vector indices apply to RV64 only, as V 1.0 requires.
- `riscv-csr.py` extracts control and status register names, numbers,
  aliases and availability rules from binutils' `include/opcode/riscv-opc.h`.
  Use `upstream` to compare every named register with GNU as on both widths.
- `powerpc.py` reads binutils' `opcodes/ppc-opc.c` and writes
  `src/arch/powerpc/vector.rs` and the generated blocks of the PowerPC
  corpora; see its own `--help`.
- `powerpc_classic.py` reads the processor flags in binutils' `ppc-dis.c`
  and `include/opcode/ppc.h` and the instruction definitions in `ppc-opc.c`.
  Run `tools/tables/powerpc_classic.py check` to verify
  `src/arch/powerpc/classic_table.rs` or use `table` to regenerate it.
- `aarch64.py` measures the AArch64 SIMD, floating-point and SVE instruction
  set against llvm-mc and writes `src/arch/aarch64/table_data.rs`,
  `table_names.rs` and the corpora `tools/mc-diff/aarch64-simd-words.txt` and
  `aarch64-sve-words.txt`, as below. The general-purpose groups that are
  families of the same shape -- named by `GP_GROUPS` in `a64.py`, and today
  the load/store exclusives, the acquire/release accesses, the atomics,
  pointer authentication and memory tagging -- are measured
  the same way and go to `aarch64-gp-words.txt`.
- `a64feat.py` reads GNU as's AArch64 feature model -- the bit numbering
  and the architecture versions of `include/opcode/aarch64.h`, the names
  `-march=`, `-mcpu=` and the `+` suffixes take and the dependencies between
  them from `gas/config/tc-aarch64.c`, and the feature set of every
  instruction from `opcodes/aarch64-tbl.h` -- and writes
  `src/arch/aarch64/cpu_data.rs`. `aarch64.py` asks it for the set of each
  form of its own table, matching the form to the opcode row that encodes
  it, and `aarch64-sys.py` for the set of each system-instruction operand
  name.
- `aarch64-movprfx.py` builds the mask table for SVE instructions
  compatible with a [MOVPRFX prefix](../../docs/aarch64-sme.md#movprfx).
  Use `table` to rebuild it and `check` to verify it.
- `aarch64-sme.py` extracts 850 arithmetic forms from the binutils
  AArch64 opcode data. The field layouts and operand restrictions follow
  [Arm DDI 0602](https://developer.arm.com/documentation/ddi0602/latest/).
  Run `tools/tables/aarch64-sme.py check` to verify the checked-in table
  or `table` to regenerate it. After `cargo build`, use `upstream` to
  compare the SME and AES2 programs in binutils 2.47. `RSASM_ORACLES`
  locates the installed cross tools and source. `BINUTILS` and `RSASM`
  can override the source tree and rsasm executable for `upstream`.
- `aarch64-sys.py` does the same for the system instructions against the
  other reference: the names come from binutils' `aarch64-sys-regs.def` and
  the `aarch64_sys_regs_*` tables in `aarch64-opc.c`, and each encoding from
  assembling that name with `aarch64-elf-as`. The generator also extracts
  profile and extension requirements for [register names and PSTATE
  fields](../../docs/architectures.md#aarch64-system-registers). The GICR result bit follows
  [Arm DDI 0601](../../docs/verification.md#primary-specifications). It writes
  `src/arch/aarch64/sysreg_data.rs` and a line per name to
  `tools/mc-diff/aarch64-sys-words.txt` (where llvm-mc agrees) or
  `tools/xas-diff/aarch64.txt` (where it does not know the name).

```console
$ tools/tables/arm.py table                     # table.rs and cpu_data.rs
$ tools/tables/arm.py check                     # exit 1 if either is out of date
$ tools/tables/arm.py audit                     # one line per row of the tables
$ tools/tables/a64feat.py table                 # rewrite cpu_data.rs
$ tools/tables/a64feat.py check
$ tools/tables/aarch64.py table --jobs 32       # about ten minutes
$ tools/tables/aarch64.py check                 # exit 1 if it is out of date
$ tools/tables/aarch64.py fit --only '^fmov$' --dump forms.txt
$ tools/tables/aarch64-probe.py 'sshr v0.8b, v1.8b, #3'   # one line, measured
$ tools/tables/aarch64-sys.py table             # a few seconds
$ tools/tables/aarch64-sys.py check
$ tools/tables/arm-mve.py table                 # arm/mve/table.rs
$ tools/tables/arm-mve.py check                 # check every MVE form
$ tools/tables/arm-mve.py upstream              # compare with GNU MVE cases
$ tools/tables/arm-attrs.py table               # about five minutes
$ tools/tables/arm-attrs.py check --quick       # a sample of the units
```

## How a form is found

llvm-mc disassembles:

- every value of the top 22 bits of a word, with the low ten bits zero, with
  bits 5-9 set (the SVE `all` pattern) and twice random;
- every value of the top 16 bits, with 64 random fills of the rest;
- eight million random words;
- every single-bit neighbour of four words of each form found so far, until
  that finds nothing new.

Each line it prints is parsed by the operand grammar in `a64.py` into a
mnemonic and operands, and the lines are grouped by *shape*: the mnemonic and
what each operand looks like, `v0.4s` and `v1.8b` being different shapes but
`v0.4s` and `v3.4s` the same. A shape is kept if it has a SIMD, floating-point
or SVE operand, if the mnemonic has a shape that does and the handwritten
encoders in `insn.rs` do not know it (`ldapur x0, [x1]` goes with
`ldapur d0, [x1]`, `cntd x0` with the rest of SVE), or if the mnemonic is one
of the general-purpose groups `GP_GROUPS` names. SME beyond `smstart`,
`smstop` and `zero {za}` is left out.

Spellings llvm-mc accepts but never prints (`uxtl`, `cmle` with three
registers, `mov z0.b, w0`) are listed in `ALIASES`, as syntax only.

## How a form is measured

For each shape, one line is assembled with every register zero -- or, where
llvm-mc refuses that, with a different register in each operand, since a
store-exclusive may not name its status register as a source as well -- and
then again with each number in it changed on its own: every register, every lane
index, and for an immediate a dense run around the printed value, the powers
of two and their neighbours, and so on outwards while llvm-mc keeps accepting
it. From the words that come back:

- a number that flips its own bits of the word is a field, or a scatter of
  bits (a vector element index, `movi`'s split `imm8`, `mov z0.d, z1.d`
  writing `z1` twice);
- one that moves a run of bits by a constant per step is affine: right shifts
  count down from the element width, `mul vl` offsets are signed;
- an immediate the word holds a function of is the bitmask immediate, the
  bitmask immediate of its complement (`bic`, `orn`, `eon`), the 8-bit
  floating-point immediate or a byte mask, whichever explains most values;
- a handful of values with codes of their own (`#90`/`#270`) is a choice;
- two registers that only move together are tied: `add z0.b, p0/m, z0.b,
  z1.b`.

A general-purpose register another operand of the baseline already names is
no evidence about this one's range, and does not end its run: llvm-mc refuses
`stxr w0, x0, [x1]`, where GNU as warns and assembles it, and every A64
register field is the same five bits wide.

Two things make ranges hard to read off llvm-mc. It takes out-of-range
immediates and truncates them (`ext v0.8b, v1.8b, v2.8b, #8` is `#0`), so a
range is grown from the printed value only while llvm-mc's word keeps
agreeing with the model, and kept only if most of its values are ones the
disassembler prints back: that tells `scvtf`'s `#1`..`#32` from the `#0`
llvm-mc also takes. And one printed shape can be several encodings: `mov
z0.s, #imm` is `dup` for `#-128`..`#127`, `dup` shifted for multiples of 256,
and `dupm` for bitmask immediates. Each shape is therefore fitted from its
sample with the smallest numbers, then from the smallest sample that fit does
not encode, and so on; the forms are tried in that order, narrowest first,
and every value a later form's transform was seen to get wrong must reach an
earlier form. A form whose signed immediate llvm-mc also takes as the
element's bits (`mov z0.h, #0xfff0` for `#-16`, `mov z0.b, #-241` for `#15`)
is marked to wrap that way, once llvm-mc has been seen to.

Every form is then assembled with random operands, the ends of each range
included, and compared with what the fit predicts; one that does not match is
reported rather than written. Finally the whole table is checked in the order
the backend tries it, on every line assembled so far.

## Files

- `a64.py` runs llvm-mc, holds the operand grammar and names the
  general-purpose groups the table covers, all shared with
  `tools/fuzz/aarch64.py`.
- `aarch64.py` sweeps, fits, checks and writes the table and corpora.
- `aarch64-probe.py` fits one line and prints what it measured, for looking
  into a form.

## AVR device profiles

`avr.py` reads [GCC 16.1's AVR device metadata](https://github.com/gcc-mirror/gcc/blob/releases/gcc-16.1.0/gcc/config/avr/avr-mcus.def).
It derives SRAM starts and flash capacity for AVRASM2, and extends the
GNU as name table with additional devices. The original GNU as profiles
take precedence for names present in both sources.

```sh
python3 tools/tables/avr.py /path/to/gcc/config/avr/avr-mcus.def --check
```

Omit `--check` to update `src/arch/avr/isa/devices.rs`.
