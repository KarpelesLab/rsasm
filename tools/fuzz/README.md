# Differential fuzzing

The fuzzers generate programs or instructions, assemble them with rsasm
and with one or two other tools, and compare
the bytes, the relocations and whether each tool took the input at all.

Treat differences as leads. Check instruction semantics and register
constraints against the ISA and relocations against the ABI. Both tools
can accept a problematic instruction or make the same mistake. The
[verification guide](../../docs/verification.md) lists primary sources
and examples of independent checks.

## Running them all

```console
$ cargo build --all-features --bin rsasm
$ tools/oracles/build.sh                     # the cross assemblers
$ tools/fuzz/run.sh                          # every fuzzer, seed 1
$ tools/fuzz/run.sh --seed 20260922 --scale 10
$ tools/fuzz/run.sh --list                   # the set and its case counts
$ tools/fuzz/run.sh riscv mips               # only these
```

`run.sh` is what CI runs, and the one thing every fuzzer has to agree on:

* `fuzz --seed N --count M` generates the same cases for the same seed and
  count, and nothing else does.
* The exit status is 0 when there are no unexplained findings. Reports
  can still include documented differences between assemblers.
* The last line is `--- <name>: <n> case(s) compared, <k> finding(s)`.
  `run.sh` reads it, and a missing line or a zero count fails the run: a
  fuzzer that found nothing because it ran nothing must not read as a pass.

Each fuzzer's own command line is unchanged and is still the way to chase a
finding down; `run.sh` prints the exact one to repeat under any fuzzer that
differed.

`--scale` multiplies every count, which is how the nightly CI run covers ten
times the ground with a seed taken from the date. `FUZZ_TIMEOUT` (1800
seconds) is how long one fuzzer may take before it is killed and read as
"did not finish".

## What each one fuzzes

| Fuzzer | Target | References | Cases from |
|---|---|---|---|
| `x86.py` | x86-64, i386, i8086 | GNU as, llvm-mc | the Intel SDM and GNU's expanded opcode table |
| `aarch64.py` | AArch64 | llvm-mc, GNU as | llvm-mc's or GNU objdump's disassembly |
| `arm.py` | A32, T32 | GNU as, llvm-mc | binutils' `arm-dis.c` syntax |
| `arm-programs.py` | A32, T32 | GNU as | whole random programs |
| `riscv.py` | RV32, RV64 | llvm-mc, GNU as | binutils' `riscv-opc.c` format strings |
| `powerpc.py` | PowerPC 32/64 | GNU as, llvm-mc | binutils' `ppc-opc.c` operand kinds |
| `mips.py` | MIPS 32/64, both endians | GNU as, llvm-mc | GNU objdump's disassembly |
| `sparc.py` | SPARC V8, V9 | GNU as, llvm-mc | GNU objdump's disassembly |
| `m68k.py` | 680x0, ColdFire | GNU as, vasm | GNU's opcode table |
| `sh.py` | SuperH | GNU as | GNU objdump's disassembly |
| `rx.py` | Renesas RX | GNU as | GNU objdump's disassembly |
| `rl78.py` | Renesas RL78 | GNU as | GNU objdump's disassembly |
| `v850.py` | V850, RH850 | GNU as | GNU objdump's disassembly |
| `msp430.py` | MSP430, 430X, 430Xv2 | GNU as | TI's user guides |
| `avr.py` | AVR, 21 cores | GNU as, GNU ld | whole random programs |
| `z80.py` | Zilog Z80 | GNU as | GNU objdump's disassembly |
| `mcs51.py` | Intel 8051 | AS, sdas8051 | whole random programs |
| `nec78k0.py` | NEC 78K0 | AS | whole random programs |
| `mos6502.py` | MOS 6502 | ca65 + ld65, vasm | whole random programs |
| `i8080.py` | Intel 8080 | AS + p2bin | whole random programs |
| `nasm.py` | the `nasm` dialect | NASM | whole random programs |

`gasfuzz.py` is the machinery the fuzzers added after the first few share:
the batch of cases in one object with a section each, the re-run without
whatever a tool rejected, a generic ELF reader that names a relocation the
way a linker computes it, and the report. `simd.py` and `gnutbl.py` belong
to `x86.py`.

## Cases from a disassembler

Several targets have no table of operand shapes to draw from -- RX and RL78
are parsed by a generated grammar, and the V850 and Z80 tables are the
assembler's own. For those, and for MIPS and SPARC where the table is large
and irregular, cases come from the other side of binutils: random bytes go
through the target's objdump, and every line that decodes becomes one case,
in the spelling GNU as reads. The disassembler's tables are not the parser's
and neither is rsasm's, so it is still an independent source, and it reaches
every operand value a form allows rather than the ones someone thought to
write down.

Three things have to be put right for a disassembled line to mean the same
thing again, and each target says which of them its lines need in its own
script:

* **Where it sits.** A branch prints the address it lands on, so a case
  carries the `.skip` that puts it back at the offset it was read from. A
  target in the top half of the address space is written as the negative
  number it stands for, since an assembler asked for `0xffffd738` computes a
  displacement far out of range.
* **What the operand is.** GNU's V850 assembler reads a branch operand as a
  *displacement* where its own disassembler prints an *address*, so those
  lines do not read back as themselves; SPARC's `call` and branches become
  `.`-relative, which also keeps llvm-mc away from a fixup it crashes on.
  MIPS needs the same for a branch, and for a different reason: rsasm and
  GNU as read a bare number there as an address and llvm-mc as the
  displacement itself, and GNU as cannot resolve an address against a
  section it is still assembling, so it leaves a `R_MIPS_PC16` against
  `*ABS*` that overflows. `. + d` means one thing to all three, and keeps
  the displacement the case was disassembled with. MIPS's `jalx` needs it
  too: its target is printed with the ISA-mode bit set, and the bit comes
  off.
* **How a register is spelled.** MIPS objdump prints a general-purpose
  register by its ABI name and without the `$` sigil -- `swl v1,-27583(t7)`
  -- which no MIPS assembler reads back, so it is asked for numbers
  (`-M gpr-names=numeric`). 95% of the MIPS cases were refused by all three
  tools over their spelling before either fix, 91% with only the targets put
  right, and 0.3% are now.

What a backend does not implement is skipped by name, with the reason in the
script, so that a missing extension cannot read as thousands of identical
findings. Those lists are the honest record of what each backend leaves out.

## What is not fuzzed, and why

The table above lists the targets with randomized coverage. Other profiles
and extensions have focused tests, including the [classic processor
examples](../vasm-check) and [vlink checks](../vobj-check).

* **The Renesas CC-RL, CC-RH and CC-RX dialects.** No Renesas assembler can
  be run here. What `tools/xas-diff` does instead is pair vendor
  source with the GNU-syntax program it means and require rsasm's bytes for
  the first to equal GNU as's for the second -- but the pairing is the thing
  under test, so a fuzzer would have to generate both halves, and generating
  the second half from the first is exactly the reading of the manual the
  test is meant to check. A fuzzer for these would need the manuals'
  expression grammar and number notation written out again, independently,
  as an oracle; the instruction encodings themselves are already covered by
  `rx.py`, `rl78.py` and `v850.py` through the GNU syntax.

The vendor and 8-bit dialects do have one, because a second assembler
reads them: `m68k.py --syntax mot` and `--syntax vasm` fuzz Motorola syntax
against GNU as `--mri` and vasm, `mcs51.py` writes each program in both AS's
and sdas8051's spelling and compares all four ways, `nec78k0.py` fuzzes
CA78K0 source against the Macro Assembler AS, whose name for the 78K0 family
is `78070`, and `nasm.py` fuzzes NASM source against NASM itself.

## x86

`x86.py` generates random x86 instructions in 16-, 32- and 64-bit mode, in
AT&T and Intel syntax, assembles them with GNU as, llvm-mc and rsasm, and
compares the bytes, the relocations and whether each assembler accepted the
line at all.

```console
$ cargo build --all-features --bin rsasm
$ tools/fuzz/x86.py fuzz --count 60000                 # all modes and syntaxes
$ tools/fuzz/x86.py fuzz --mode 16 --syntax intel --only '^(push|pop)$' --seed 3
$ tools/fuzz/x86.py fuzz --count 200000 --out findings.tsv --limit 50
$ tools/fuzz/x86.py check --mode 32 lines.txt          # one instruction per line
```

Instructions come from forms that are not rsasm's own tables. The
general-purpose set, system instructions, the x87 set and a slice of SSE/AVX
are written from the Intel SDM in `x86.py`. Operands are drawn per mode,
including 16-bit ModRM addressing, SIB forms, address-size overrides, segment
overrides, boundary immediates, external symbols and branches that need
relaxation. `--mutations` (default 0.25) is the fraction of cases deliberately
made invalid.

The SIMD and newer extensions — AVX-512 and every subset, FP16, AVX10.2, the
VEX additions, FMA4, XOP, BMI, TBM, AMX, CET, Key Locker and the system
instructions after them — are read from GNU binutils' expanded opcode table
(`opcodes/i386-tbl.h` in the source tree `tools/oracles/build.sh` unpacks),
which `gnutbl.py` decodes; `simd.py` turns each row into a form. Their cases
pick a vector length the row allows, the EVEX-only registers, a memory
operand whose displacement lands on and off every disp8\*N scale, and, where
the row takes them, a writemask, `{z}`, a `{1toN}` broadcast and embedded
rounding or `{sae}`; a mutated case gets a decorator that should be refused.
`--forms all` (the default) draws half the cases from each set. Both
`--forms all` and `--forms simd` require the binutils tables. Use
`--forms base` to run just the hand-written cases without those tables.
APX's rows are the one family read from that table and
not fuzzed: its pseudo-prefixes and `{dfv=...}` are not shapes this renderer
writes, so its forms live in the corpora instead (`x86-64-apx.txt`).

`gnutbl.py` doubles as a way to look a row up:

```console
$ tools/fuzz/gnutbl.py 'vpdpbusd|vaddph'       # by mnemonic
$ tools/fuzz/gnutbl.py --cpu AVX512_FP16        # by CPU flag
```

`check.sh` assembles instructions from standard input one at a time with all
three assemblers and prints each result, which is handy for a handful of lines.

Every case goes in a section of its own, so one run of each assembler covers a
batch of 200; a batch with errors is reassembled without the rejected cases.
16-bit mode is `.code16` in 32-bit ELF for all three tools. Runs are seeded
(`--seed`) and spread over the CPUs (`--jobs`).

### Reading the report

- **rsasm**: GNU as and llvm-mc agree and rsasm does not. These are the
  findings. The exit status is 1 when there are any.
- **split**: the references disagree. Listed with the one rsasm follows, for a
  person to decide; a settled answer belongs in a corpus under `tools/gas-diff`
  or `tools/mc-diff`, with a comment.
- **convention**: the references disagree in a way a rule in `KNOWN_SPLITS`
  explains — prefix order, gas dropping a redundant segment override, gas
  reading an unknown register name as a symbol in Intel syntax — and rsasm
  follows one of them. **convention-other** is the same where rsasm follows
  the side the rule marks as the wrong one to copy; those are listed too.

Findings are grouped by table row, mutation and prefix, most frequent first,
each with its shortest example.

For syntax differences, the x86 backend generally follows GNU as.
The backend follows LLVM on a few unusual forms, including Intel
`jmp seg, off` with two operands and `callw` in Intel syntax, `arpl` with a
32-bit register, `fcoml %st(1)`, suffixed `loopel` and `cmpxchg8bq`, and
64-bit-mode quirks such as Intel `sysret` being ambiguous without a size.

In the SIMD forms the known splits are llvm-mc's: it ignores a `{z}` with no
writemask, takes an index-only VSIB address in 16-bit mode, rounds
`vp2intersectd`'s odd mask register down, refuses some AT&T length spellings
(`vcvtph2bf8y`) and the Xeon Phi prefetches in Intel syntax, assembles the
FP16 complex multiplications with a repeated register, reads an unsized
`vcvtsi2ss` memory operand outside long mode as ambiguous, and still takes
`{sae}` on some 256-bit AVX10.2 conversions. For the EVEX `vmovq` load and
store the two pick different, equally valid opcodes, and rsasm follows
llvm-mc, as the corpora note.

## ARM

`arm.py` generates random A32 and T32 instructions, assembles them with GNU
as, llvm-mc and rsasm, and compares bytes, relocations and accept/reject.
The forms come from the instruction tables in binutils'
`opcodes/arm-dis.c` — read at run time for their mnemonics and operand
*syntax* only, never their encodings, and independently of
`tools/tables/arm.py`, which writes the table rsasm encodes from. The
instructions whose syntax a format string does not spell out — the
data-processing second operand, the addressing modes, the register lists,
the branches, `msr`/`mrs`, the NEON modified immediate and the structure
transfers — are written out in `SHAPES`.

```console
$ cargo build --all-features --bin rsasm
$ tools/fuzz/arm.py fuzz --count 20000
$ tools/fuzz/arm.py fuzz --target thumb --only '^vld' --seed 7
$ tools/fuzz/arm.py check --target arm lines.txt        # one per line
```

The references run as ARMv7-A with the security, virtualization and divide
extensions and an FPU (`-march=armv7ve -mfpu=neon-vfpv4`, and llvm-mc with
the matching `-mattr`), which is what this backend claims. A quarter of the
cases are deliberately invalid.

For selected Thumb operations, `thumb_encodings` derives the legal
encodings from the Arm instruction descriptions before consulting the
other assemblers. Both `check` and `fuzz` apply these rules, even when all
tools agree. The rules cover single-register transfers through SP,
PC-relative arithmetic and the unpredictable `add pc, pc` form.

For example, `ldm sp, {r8}` needs the wide scalar load. The narrow
SP-relative transfer can only name R0–R7, and wide LDM requires at least
two registers. GNU as 2.47 can produce `ldr r0, [sp]` and LLVM 22 can
produce a one-register wide LDM. Adding `.n` requires a diagnostic.
See the [verification examples](../../docs/verification.md#fuzzing-and-table-generation).

`KNOWN_SPLITS` records cases where the two comparison tools differ,
such as register restrictions, relocation choices and Thumb instruction
width. `DEVIATIONS` records other deliberate differences, including
the interpretation of coprocessor 9 transfers and conditions on NEON
`vaddl` and `vsubl`. A panic is always a finding.

## MSP430

`msp430.py` does the same for the MSP430 backend against `msp430-elf-as`
from `tools/oracles/build.sh`, for the 430, 430X and 430Xv2 instruction sets:
random instructions in every addressing mode and size, MSP430X extension-word
and address instructions, `rpt`, jumps to numbers and labels, the polymorphic
branches, and a share of deliberately invalid cases. Each case refers to a
label of its own and to an undefined symbol, so relocations are compared as
well as bytes.

```console
$ cargo build --all-features --bin rsasm
$ tools/fuzz/msp430.py fuzz --count 100000 --seed 6
$ tools/fuzz/msp430.py fuzz --isa 430x --only '^(mova|calla)$'
$ tools/fuzz/msp430.py check --isa 430 lines.txt
```

There is one reference, so a finding is any case the two treat differently
that is not one of rsasm's recorded deviations (`DEVIATIONS` and `ACCEPTED`
in the script, and the backend's documentation). Runs of 100,000 cases with
seeds 6 and 7 find none.

## Environment

| Variable | Default |
|---|---|
| `RSASM` | `target/debug/rsasm` under the repository root |
| `GAS` | `as` (must handle `--32` and `--64`) |
| `LLVM_MC` | `llvm-mc` (verified with LLVM 22) |
| `RSASM_ORACLES` | `target/oracles` under the repository root: the cross assemblers, and the binutils source some fuzzers read their forms from |

A reference that is not installed fails the fuzzer rather than being
skipped, so a machine that has lost one cannot read as a pass.

## AArch64

`aarch64.py` fuzzes the AArch64 backend, SIMD, floating point and SVE above
all, and the general-purpose groups the encoding table covers with them --
the exclusives, the atomics, pointer authentication and memory tagging --
against llvm-mc and GNU as.

```console
$ cargo build --all-features --bin rsasm
$ tools/fuzz/aarch64.py fuzz --count 100000            # needs RSASM_ORACLES for GNU as
$ tools/fuzz/aarch64.py fuzz --only '^(ld|st)[1-4]' --mutations 0.6 --seed 3
$ tools/fuzz/aarch64.py fuzz --source gnu --count 50000  # GNU objdump's spellings
$ tools/fuzz/aarch64.py check --no-gas tools/mc-diff/aarch64-sve-words.txt
```

There is no table of forms here. Cases are llvm-mc's own disassembly of
random instruction words, weighted towards the AdvSIMD, floating-point and
SVE encoding groups, so every form llvm-mc prints is reachable with operands
of every value; the words that land outside those groups are what reaches
the general-purpose ones; the backend's table was measured from llvm-mc too, but by
assembling, so the disassembler's view is an independent one. `--mutations`
(default 0.25) is the fraction of cases then changed into likely-invalid ones:
a number moved past its range, an arrangement or register width swapped, an
operand dropped.

Each tool assembles a batch at a time. Every AArch64 instruction is one
word, so the fuzzer can split the output into individual results. It
retries a failed batch without the rejected lines. The report uses
`mc-only`, `gas-only` and `neither` for disagreements between the two
external assemblers. The `rsasm` class identifies cases to investigate.

The `arm-rule` class checks the Arm ARM's `Unpredictable_LDPOVERLAP`
constraint independently. For example, GNU as and LLVM 22 can both emit
`ldnp s8, s8, [x13, #244]`. The fuzzer checks the source registers and
the Rt and Rt2 fields of the emitted word. It requires rsasm to diagnose
the identical destinations. Silently accepting that pair is a finding,
even if the instruction bytes match both tools.

The backend also diagnoses over-wide immediates, store-exclusive status
registers overlapping their sources and loads with unpredictable
writeback. The `--source gnu` option takes the cases from GNU
objdump's disassembly instead, which is how the spellings GNU as source is
written in get tried. Lines for what the backend leaves out are dropped rather than
counted: SME's ZA array and lookup tables, predicates as counters, and the
multi-vector operands of SME2 (two register lists in one instruction).

| Variable | Default |
|---|---|
| `RSASM` | `target/debug/rsasm` under the repository root |
| `RSASM_ORACLES` | `target/oracles`, for `bin/aarch64-elf-as` and `-objdump` |
| `GAS` | `$RSASM_ORACLES/bin/aarch64-elf-as` |
| `LLVM_MC` | `llvm-mc` (verified with LLVM 22) |

## PowerPC

`powerpc.py` generates random AltiVec, VSX, POWER8, POWER9 and POWER10
instructions for `powerpc64`, `powerpc64le` and `powerpc`, assembles them with
GNU as 2.47 (`-mfuture`), llvm-mc and rsasm, and compares the same way: bytes,
relocations and accept/reject decision, one section per case.

```console
$ cargo build --all-features --bin rsasm
$ tools/oracles/build.sh                              # GNU as and the binutils source
$ tools/fuzz/powerpc.py fuzz --count 120000 --seed 1   # all three targets
$ tools/fuzz/powerpc.py fuzz --target powerpc64le --only '^xx' --seed 3
$ tools/fuzz/powerpc.py check --target powerpc lines.txt
```

The forms come from binutils' `opcodes/ppc-opc.c`, read at run time for each
instruction's mnemonic and the kind and range of each operand, never for its
encoding, so the fuzzer shares nothing with rsasm but the list of
instructions. Operands are drawn per kind: register numbers written bare or
with their `%v`, `%vs`, `%r` or `%f` names, immediates at and near the ends of
their range, displacements at the multiple their form requires, the R bit,
and `sym@l` and `sym@pcrel` references. `--mutations` (default 0.25) makes a
fraction invalid: out-of-range or misaligned values, a register past its bank
or from another one, an odd VSX pair, an operand too many or too few, an R of
1 with a base register. The [unsupported instructions](../../docs/limitations.md)
(the MMA accumulators, POWER11's AES instructions, the privileged set) are left
out of the table.

The classes are x86.py's, plus **deviation**: both references agree and rsasm
refuses on purpose. There are two: a doubleword instruction in 32-bit code,
and a register name from the wrong bank (`%vs3` where a GPR goes), which both
references read as its number, GNU as with a warning. The known splits
between the references are GNU as accepting more mnemonics, operands and
ranges than llvm-mc (rsasm accepts them too), llvm-mc accepting register
numbers and immediates past the end of their field (rsasm refuses them, as
GNU as does), the relocations llvm-mc writes for DS-form and `@pcrel`
references in 32-bit code (rsasm writes GNU as's), and `@pcrel` with an R of
0 (GNU as writes it, llvm-mc refuses or mis-encodes it, and rsasm refuses
it). A run of 600,000 instructions, 200,000 per target, finds no case where
rsasm differs from both references and no split outside those.

| Variable | Default |
|---|---|
| `RSASM` | `target/debug/rsasm` under the repository root |
| `RSASM_ORACLES` | `target/oracles`, for `bin/powerpc64-linux-gnu-as` and `src/binutils-2.47` |
| `GAS` | `$RSASM_ORACLES/bin/powerpc64-linux-gnu-as` |
| `LLVM_MC` | `llvm-mc` (verified with LLVM 22) |

## The 8051

`mcs51.py` generates random whole 8051 programs from a table of forms written
from Intel's MCS-51 instruction set — labels with forward and backward
references, generic `JMP` and `CALL`, bit addresses, `DB`/`DW`/`DS`, and
code placed just short of a 2 KiB block boundary — and assembles each with
rsasm, with the Macro Assembler AS and with SDCC's sdas8051 and sdld, all
from `tools/oracles/build.sh`. A program both references can read is written
in both spellings and compared four ways; the rest, AS only.

```console
$ cargo build --all-features --bin rsasm
$ tools/fuzz/mcs51.py fuzz --count 20000
$ tools/fuzz/mcs51.py fuzz --count 20000 --as-only --seed 7
$ tools/fuzz/mcs51.py corpus as     # the one-line corpus for tools/xas-diff
```

`--mutations` (default 0.25) is the fraction of programs made invalid: an
operand out of range, reserved space that pushes a branch out of reach.
Programs are classified as in the module comment: **rsasm** findings, and
the known places where the references and rsasm part — **lenient** (sdas8051
truncates an operand AS and rsasm refuse), **strict** (sdld refuses an `LJMP`
below 0 that AS takes as a 16-bit value), **boundary** (an `AJMP` or `ACALL`
in the last two bytes of a block; see `tools/xas-diff/README.md`) and
**first-pass** (AS stops after a first pass in which it guessed a forward
`JMP` or `CALL` short). Two runs of 40,000 programs each, one mixed and one
AS-only, find no case where rsasm differs.

## The 78K0

`nec78k0.py` generates random whole 78K0 programs from a table of forms
written from NEC's *78K/0 Series User's Manual: Instructions* and assembles
each with rsasm in its CA78K0 dialect and with the Macro Assembler AS, whose
name for the family is `78070`. Programs are labels with forward and backward
references, equates, `DB`/`DW`/`DS`, every addressing mode the backend claims
-- short direct and SFR addresses over the whole of both windows, `!addr16`,
`[HL+byte]`, the bit terms, `CALLF`, `CALLT` and all three widths of branch --
with registers in both spellings and numbers in each radix the two share.

```console
$ cargo build --all-features --bin rsasm
$ tools/fuzz/nec78k0.py fuzz --count 3000
$ tools/fuzz/nec78k0.py check prog.s        # one program, or a corpus file
$ tools/fuzz/nec78k0.py corpus lines > tools/xas-diff/78k0.txt
$ tools/fuzz/nec78k0.py corpus pairs > tools/xas-diff/78k0-pairs.txt
```

Nearly every program reads the same to both assemblers, so one text goes to
both. Two operands do not, and a case then carries a spelling each and the
bytes are compared: NEC's `CALLF !addr11` and `CALLT [addr5]` name the target
address, 0800H to 0FFFH and an even 40H to 7EH, where AS reads the 11- and
6-bit number the opcode holds, which is that address less 0800H or 40H.
`PSW` and `SP` need no second spelling, only a prelude: AS has no name for
either, and the code table's own rows say they are the short direct addresses
FF1EH and FF1CH, so the AS half is assembled after two `EQU`s.

`--mutations` (default 0.25) is the fraction of programs made invalid: an
operand out of range, an addressing mode a mnemonic has not got, reserved
space that pushes a branch out of reach. Programs are classified as in the
module comment: **rsasm** findings, and **align**, where AS only warns about
the odd short direct or SFR address of a `MOVW` that rsasm refuses. The forms
the two spell differently for reasons nothing settles -- a bare `BR`, `[HL+0]`,
an address outside both windows, `ADDW` on a pair that is not `AX` -- are
listed in the module comment and not generated. 12,000 programs at
`--mutations 0.4`, and the 1,276 one-line cases of `tools/xas-diff/78k0.txt`,
find no case where rsasm differs.

# m68k

`m68k.py` generates random 680x0 and ColdFire instructions for one CPU model
at a time (`--cpu 68030`, `--cpu 5475`, `--cpu all`), in GNU syntax, in
Motorola syntax against GNU as `--mri`, or in Motorola syntax against vasm,
and compares the bytes, the relocations and the accept/reject decisions.

```console
$ cargo build --all-features --bin rsasm
$ tools/fuzz/m68k.py fuzz --cpu all --syntax all --count 400000
$ tools/fuzz/m68k.py fuzz --cpu 68020,68040 --syntax vasm --count 50000
$ tools/fuzz/m68k.py fuzz --cpu 68040 --syntax mot --only '^fmove' --seed 3
$ tools/fuzz/m68k.py corpus --first --cpu 68040 --syntax gas
$ tools/fuzz/m68k.py check --cpu 68020 --syntax gas lines.txt
```

Its forms are GNU's own opcode table, read out of the binutils source by
`tools/tables/m68k.py` rather than from rsasm's generated copy, and its
operands are drawn per operand kind the way `tc-m68k.c` matches them: every
addressing mode a kind takes, 68020 full extension words where the CPU has
them, register lists, k-factors, float literals, MMU and control registers,
symbols, and branches whose targets move as the batch relaxes. By default
only the instructions rsasm encodes from that table are generated; `--all`
adds the 68000-68020 integer set, where rsasm deliberately assembles what is
written and GNU as substitutes (`addw #1` becomes `addq`), so expect findings.

Against vasm each case also goes to GNU as `--mri`, and one where vasm alone
differs from rsasm is a **split**, counted rather than listed (`--splits`
lists them): vasm and GNU as part ways by design (which names a 68000 takes as
registers, `movep` to `(An)`, one-operand `fsub.x`), and rsasm follows GNU as.
That mode is where extended and packed float immediates are checked, which GNU
as gets wrong or refuses.

What rsasm deliberately does differently from GNU as is not generated, since
one refused line moves every later label in its batch; `deviates` and
`mri_skips` in the script list each with its reason. A run of 400,000 cases
over every CPU in both syntaxes, and 100,000 against vasm, finds nothing.
## AVR

`avr.py` generates whole random AVR programs and compares what `avr-elf-as`
and rsasm make of them: labels in several sections, instructions from every
row of GNU binutils' opcode table (`include/opcode/avr.h`) with operands of
every shape, branches forward and back across `.skip`s that put some of them
out of reach, the `lo8()` family of modifiers on numbers, labels and
undefined symbols, data, alignment and `.org`, for one of twenty-one cores.

```console
$ cargo build --all-features --bin rsasm
$ tools/fuzz/avr.py fuzz --count 3000 --seed 1
$ tools/fuzz/avr.py fuzz --core avrtiny --count 500 --mutations 0.5
$ tools/fuzz/avr.py check --core avr5 prog.s
```

Both objects are read the way `tools/mc-diff/canon.sh` reads them, with
`e_flags` and `.avr.prop` too; symbols are declared at the top of each
program, so they come in the same order. A program with nothing undefined is
also linked by `avr-elf-ld` at address 0 with its sections end to end (and
`--no-stubs` for the cores with a 22-bit program counter) and compared with
`rsasm -f bin`, which checks every displacement and every relocated value.
`--mutations` (default 0.25) is the fraction of programs given one statement
meant to be refused.

A program is **agree** (the same object and image, or both refused),
**rsasm** (a finding, shown after removing every statement it does not need),
or **known**, where rsasm differs on purpose: it refuses an `ldi` constant
below -255, an AVR-tiny `lds`/`sts` address outside 0x40-0xbf, a `call` past
22 bits and `pm()` of an odd number, which GNU as keeps the low bits of with
at most a warning, and assembles `lo8(gs())` of a number, on which GNU as
stops with "unknown relocation type".

| Variable | Default |
|---|---|
| `RSASM` | `target/debug/rsasm` under the repository root |
| `RSASM_ORACLES` | `target/oracles`, with `avr-elf-as`, `avr-elf-ld` and `avr-elf-objcopy` in `bin` |

## RISC-V

`riscv.py` generates RV32 and RV64 instructions from the opcode table in
binutils' `opcodes/riscv-opc.c`, read at run time for each row's mnemonic,
the XLEN it is for and its operand *format string* -- what `riscv_ip` in GNU
as reads to parse operands -- never for its encoding. What each letter of
that string means is written out in the script from the same source, and is
the only RISC-V knowledge in it; a row whose format uses a letter the script
does not generate is skipped rather than guessed at.

```console
$ tools/fuzz/riscv.py fuzz --count 20000
$ tools/fuzz/riscv.py fuzz --target riscv32 --only '^f' --seed 7
$ tools/fuzz/riscv.py check --target riscv64 lines.txt
```

Both references run with linker relaxation on -- GNU as needs no asking,
llvm-mc wants `+relax` -- because rsasm has it on as GNU as does. It is what
puts an `R_RISCV_RELAX` beside each relocation a linker may rewrite, leaves a
reference to a label in the case's own section to the linker, and hands an
alignment in code to it as an `R_RISCV_ALIGN`.

The references part ways often enough to need rules: GNU as fills the field
of a branch it relocates in with the distance as it stands and llvm-mc leaves
it empty, GNU as does not run an alias through compression, and it expands
`li` into a longer sequence for some values; llvm-mc truncates a value past
the end of a field where GNU as refuses it. rsasm follows llvm-mc, which is
the [RISC-V comparison tool](../../docs/architectures.md), except for the relaxation
markers, which are GNU as's. That mixture is the first deviation listed --
GNU as's relocations with llvm-mc's bytes, which is also why the section's
tail is not padded -- and the other two are that rsasm takes a bare symbol in
a twelve-bit field where both references insist on `%lo`, and reads the
twenty-bit field of `lui` and `auipc` as signed as well as unsigned.

One case in eight is a small program rather than a single instruction: a
forward branch to the label the harness defines after every case, over a
gap drawn from the distances that sit on and just past the reach of each
branch form. That is the only way the choice between a two-byte branch, a
four-byte one and the opposite branch over a `jal` is reached at all.

Running it found the aliases both references read and rsasm did not (`and
a0, a1, 4` for `andi` and the rest of that family, `csrw frm, 3`, `move`,
`sgt`, `zext.b`, the `sext`/`zext` shift pairs, `scall`, `sbreak`,
`fmv.s.x`, `jr off(rs)`), an `sext.b` whose second shift came out logical
instead of arithmetic, a `csrrw x0, cycle, x0` compressed to `c.unimp`, and
a conditional branch past +-4 KiB that was refused where both references
write the opposite branch over a `jal`.

## MIPS, SPARC, SuperH, RX, RL78, V850 and the Z80

These take their cases from GNU objdump (see
[Cases from a disassembler](#cases-from-a-disassembler)). MIPS and SPARC
have llvm-mc as a second reference; the rest have GNU as alone, so a case is
`agree`, a named `deviation`, or a finding.

```console
$ tools/fuzz/mips.py fuzz --count 20000 --target mips64el
$ tools/fuzz/sparc.py fuzz --count 12000 --only '^f' --seed 7
$ tools/fuzz/z80.py check lines.txt
```

GNU as runs with `.set noreorder`, `.set nomacro` and `.set noat` for MIPS:
it otherwise moves instructions into branch delay slots and invents `nop`s,
and the backend does not.

ELF has no class for a 16-bit target, so the Z80's cases get a sixteen-byte
slot each with `.org` and are compared as images -- rsasm's `-f bin` against
the reference's object through `objcopy`. Relocations are not compared
there; `tools/xas-diff` covers the relocated forms.

Three deviations are shared, and each was checked by linking a differing
case with the target's own `ld` and comparing the image:

- **resolves-a-numeric-target** -- GNU as leaves a branch to a number to the
  linker, with the whole value as the addend, where rsasm computes the
  displacement. The linked images are identical.
- **fills-in-a-relocated-field** -- GNU as computes the value *and* emits
  the relocation for it; rsasm leaves those bits zero. With RELA the addend
  is what the linker uses.
- **relocates-an-absolute-target** -- the other way round: GNU as works the
  displacement out as if the section were at zero and emits nothing, where
  rsasm keeps the relocation and must therefore take the long form of a
  relaxable branch.

Two references failing are handled rather than counted: llvm-mc 22 crashes
on SPARC's `call` with an absolute value, and GNU as 2.47 gives up on some
RL78 branches with "Infinite loop encountered whilst attempting to compute
the addresses of symbols". The harness halves a batch a tool gave up on
until it finds the case, drops that reference for it, and counts it as
`skipped`.

A share of the cases is a branch to the label the harness defines after
every case, over a gap drawn from the distances that sit on and just past
the reach of each branch form. An instruction on its own never reaches the
part of an assembler that chooses a branch's width, and that is where the
RL78's two differences are.

Running them found, in SPARC: `mov<cc> %fccN` encoded with the integer
condition codes instead of the floating-point ones, `movre`/`movrne`, the
missing `swap`, `ldstub`, `taddcctv`, `tsubcctv`, `clrb`/`clrh`/`clrx` and
`b`, an address whose base register is the hardwired zero (`[ 0x66 ]`,
`jmpl -2347, %l2`), and the two-operand trap written as one address.

In MIPS, as each of the three fixes above put more of the disassembly in
reach: `jalx`, the eight condition flags `$fcc0`-`$fcc7` that `c.cond.fmt`
and the COP1 branches can name, and the conditional moves `movf`, `movt`,
`movf.fmt` and `movt.fmt` that go with them; then the immediate traps
(`tgei`, `tgeiu`, `tlti`, `tltiu`, `teqi`, `tnei`), every branch-likely
form (`beql`, `bnel`, `blezl`, `bgtzl`, `bltzl`, `bgezl`, `bltzall`,
`bgezall`, `bc1fl`, `bc1tl`, and the `beqzl` and `bnezl` macros), `dneg`
and `dnegu`, and a linking REGIMM branch written on `$ra`, which GNU as
refuses and rsasm now refuses too. The skip list gave up a dozen names it
had no business carrying along the way -- `b`, `bal`, `li`, `la`, `move`,
`mul`, `slt`, `sltu`, `dmult`, `dmultu` and the rest that the backend does
assemble. Two conventions are left, both recorded in `mips.py`: llvm-mc
rounds a double in an odd floating-point register down to the even half of
the pair where GNU as encodes the number written, and it assembles that
`bltzal $ra`.

SuperH, RX, V850 and the Z80 found nothing, and the RL78's two are GNU as's:
it wraps the field of the `br $!` it expands a long branch into, and it
writes six bytes where a three-byte conditional branch still reaches.

## The 6502, the 8080 and NASM source

Three more whole-program fuzzers, each against the assembler its dialect is
written for.

```console
$ tools/fuzz/mos6502.py fuzz --count 16000
$ tools/fuzz/i8080.py fuzz --count 12000 --mutations 0.5
$ tools/fuzz/nasm.py fuzz --count 1200 --seed 7
$ tools/fuzz/nasm.py check prog.asm --format elf64
```

`mos6502.py` builds programs from a table of the 151 official NMOS opcodes
written from the datasheet, renders each in ca65's spelling and, where the
constructs are shared, in vasm's, and compares the image `ca65` and `ld65`
produce -- and `vasm6502_oldstyle -Fbin`'s -- with `rsasm -f bin`. Branches
are placed so their displacement is exactly 0, 1, 125, 126, 127 forward and
-2, -126, -128 back.

`i8080.py` does the same for all 244 8080 opcodes against the Macro
Assembler AS and `p2bin`, with `ORG`, `EQU`/`SET`, `DB`/`DW`/`DS`, `$` and
every radix both read. Some byte expressions that
[Intel permits](../../docs/retro-variants.md#z80-family) exceed AS's
range. For those cases the generator supplies the original expression to
rsasm and its unsigned byte value to AS, and compares both complete images.

`nasm.py` gives whole NASM programs to NASM and to `rsasm -d nasm` for
`bin`, `elf32`, `elf64`, `win32` and `win64`: flat images byte for byte, ELF
objects section by section with relocations and global symbols, COFF objects
through `tools/coff-diff/canon.sh`.

Each records the places its two assemblers part company as named rules with
a citation. `nasm.py` also carries, at the head of the script, the
differences it found that are *not* generated -- each with a whole program
that shows it and the reason rsasm does not follow NASM there: NASM
assembles some of them with a warning where rsasm stops, writes a
relocation over the field next to the one it belongs to in another, and
binds a reference to a symbol a linker may still preempt in a third. The
entries are numbered, and a number stays with its entry once it is settled,
so what the script cites never moves; an entry settled by fixing rsasm is
struck from the list and generated again.
