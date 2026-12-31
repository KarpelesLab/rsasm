# Classic processor variants

[Documentation](README.md) · [Architecture overview](architectures.md)

Pick a target with `-a`. A model name also selects the initial instruction set.
Use `--list-arch` for the names built into your copy of rsasm. The examples
below use the [source files shared with vasm](../tools/vasm-check/cases).

```sh
rsasm -a 8086 -f bin -o real.bin tools/vasm-check/cases/8086.s
rsasm -a thumbv4t -o thumb.o tools/vasm-check/cases/thumbv4t.rsasm.s
rsasm -a m68k --mcpu=68020,68882,68851 -o math.o tools/vasm-check/cases/68020.s
rsasm -a cfv4e -f bin -o mac.bin tools/vasm-check/cases/cfv4e.s
rsasm -a 68080 -f bin -o apollo.bin tools/vasm-check/cases/68080.s
rsasm -a powerpc --mcpu=e500 -o spe.o tools/vasm-check/cases/e500.s
```

## 80x86 and IA-32

The default syntax is AT&T. Write source before destination, `%` before
registers and `$` before immediates. The suffixes `b`, `w` and `l` request
8-, 16- and 32-bit operands. An 8-bit operand works in either code mode.

```asm
.code32
movb %al,%bh
movw %bx,%ax
movl 8(%ebx,%ecx,4),%eax
```

| Target | Initial mode | Processor checks |
|---|---|---|
| `i8086` | 16-bit | Generic x86, permits later instructions in 16-bit code |
| `i386`, `ia32` | 32-bit | Generic x86 |
| `8086`, `8088` | 16-bit | No immediate shifts except by one, no 32-bit size prefixes |
| `80186`, `80188`, `i186` | 16-bit | Adds immediate shifts, `enter`, `leave`, immediate `push` |
| `80286`, `i286` | 16-bit | Adds protected-mode operations such as `clts` and `arpl` |
| `80386` | 32-bit | Adds 32-bit operands and addresses, FS and GS, near conditional branches |
| `80486`, `i486` | 32-bit | Adds `bswap`, `invlpg` and other 486 instructions |
| `i586`, `pentium` | 32-bit | Adds `rdtsc` and `cmpxchg8b` |
| `i686`, `pentiumpro` | 32-bit | Includes conditional moves and P6 floating-point comparisons |

Use `--mcpu=i386`, `--march=i386` or `.cpu i386` to impose the 386 checks on
an existing x86 target. These selectors keep the output architecture. For
16-bit code on a 386, use `-a 80386` with `.code16`. Changing the code mode
leaves the CPU checks in place. For a 32-bit ELF object use a 16- or 32-bit
target, including when assembling on a 64-bit host.

On the pre-386 processors a conditional branch beyond short range becomes
an inverted short branch over a near jump. An external destination gets a
16-bit PC-relative relocation on the jump. The 386 and 486 profiles accept
`movl %tr6,%eax` and `movl %ebx,%tr7`. The [80386](https://datasheets.chipdb.org/Intel/x86/386/manuals/386intel.pdf#page=188)
has TR6 and TR7. The [80486](https://bitsavers.trailing-edge.com/components/intel/80486/i486_Processor_Programmers_Reference_Manual_1990.pdf)
adds TR3 through TR5 for cache tests. The numbered profiles reject other test
registers. They do not track individual chip steppings or optional external
math coprocessors. Use the generic modes
for MMX and later vector extensions.

## ARMv1 through ARMv4T

| Target | Instruction set |
|---|---|
| `armv1` | Original ARM instructions, including 26-bit status writes such as `teqp r0,r1` |
| `armv2` | Multiply and multiply-accumulate |
| `armv2a`, `armv2s` | Includes `swp` |
| `armv3` | Status register access with `mrs` and `msr` |
| `armv3m` | Long multiplies |
| `armv4`, `armv4xm` | Halfword and signed loads. The XM variant excludes long multiplies |
| `armv4t`, `armv4txm` | Starts in ARM state and allows `.thumb` and `bx` |
| `thumbv4t`, `thumbv4txm` | Starts in Thumb state and allows `.arm` |

These targets start with `softvfp`. The generic `arm` and `thumb` targets
default to ARMv7VE with NEON and VFPv4. An in-source `.arch` changes the
core independently of `.fpu`.

ARM and Thumb default to unified syntax. Use `.syntax divided` for old
sources and switch back with `.syntax unified`. In divided syntax give
arithmetic immediates and address offsets a `#` prefix and omit width
suffixes. ARM conditions go before flag, transfer size and addressing
suffixes, as in `addeqs r0,r1,#1`, `ldreqb r0,[r1]` and `ldmeqia r0!,{r1,r2}`.

In divided Thumb syntax, write `add r0,r0,#1` for the narrow flag-setting
operation that unified syntax spells `adds r0,r0,#1`. A low-register copy
such as `mov r0,r1` encodes as an add-by-zero even on newer CPUs. Use
unified syntax on ARMv6 or later to preserve flags on low-register copies.
Divided Thumb also accepts `ldsb` and `ldsh`, implies writeback on block
transfers when the base is outside the list, and spells NOP as `mov r8,r8`.

On ARMv4T, `b` and conditional branches stay narrow.
The displacement ranges are −2048 to 2046 bytes for `b` and −256 to 254
bytes for a conditional branch. `bl` has a signed 23-bit byte displacement.
Place a literal pool with `.ltorg` within reach of `ldr r0,=value`.

Mark Thumb functions with `.thumb_func` and ARM functions with
`.type name,%function`. Calls that require an interworking veneer on
ARMv4T must go through a linker. Flat output cannot supply the veneer.

## Motorola 680x0 and CPU32

The targets `68000`, `68010`, `68020`, `68030`, `68040`, `68060`,
`cpu32` and their part numbers use Motorola syntax by default. Indent
instructions to distinguish them from labels. Use `-d gas` for GNU
registers such as `%d0`. See [the dialects guide](dialects.md).

`m68k` selects the 68020. The 68020 and 68030 enable the 68881/68882 FPU
and 68851 instruction set by default. Select extensions as a comma-separated
list with `-a`, `--mcpu`, `--march`, `.cpu` or `.arch`. A `no-` prefix
disables an extension, for example `--mcpu=68020,no-68851`.

```asm
        .arch 68020,68882,68851
        fadd.x fp0,fp1
        pflusha
        .arch cpu32
        tblu.w d0:d1,d2
        tblsn.l 4(a0),d4
```

Motorola source can also select processors and optional units inline.

```asm
        machine mc68020
        fpu 3
        fadd.x fp0,fp1
        fpu 0
        chip 68020/68881/68851
        fpu
        fnop
        pflusha
```

* The vasm directive `MACHINE` accepts a CPU or adds an external
  `68881`, `68882` or `68851`. `MACHINE 68020` selects the CPU alone
  and retains explicitly enabled external units.
* `FPU` enables an external floating-point unit at ID 1. `FPU n`
  selects ID 1 through 7. `FPU 0` removes the external FPU. Integrated
  FPUs stay available at ID 1.
* The MRI directive `CHIP` accepts a CPU followed by optional
  slash-separated coprocessors. It retains the current external units,
  including those enabled by the initial CPU selection.

Use `.fopt id=3` to change the coprocessor ID in subsequent FPU
instructions. The ID can be a constant expression from 0 to 7 and defaults
to 1. This directive leaves the selected processor and optional units
unchanged. On `FNOP` rsasm replaces all three ID bits. GNU as 2.47 leaves
the low bit set on this instruction even when given an even ID.

Floating-point branches accept `FBEQ.W` and `FBEQ` for a 16-bit
displacement and `FBEQ.L` for 32 bits. This applies to all `FBcc`
conditions.

A 68020 full extension word can suppress the base with `za0`–`za7` or
`zpc`, and the index with `zd0`–`zd7` or `za0`–`za7`. For instance,
`move.l 4(za2,zd2.l*2),d0` encodes both suppression bits. Motorola syntax
retains the unused index size and scale. GNU syntax clears those bits.

An operand size such as `:w` or `.l` can select a displacement or absolute
address size. On immediates and branch targets the instruction selects the
field width. For example, `move.l #x:w,%d0` has a 32-bit immediate and
`bra.w x:b` has a 16-bit displacement. With a GNU relocation, put the size
last to select a field. `x@GOT:w` requests a word, `x:w@GOT` leaves the
size up to the addressing mode and `x.w@GOT` references a symbol named `x.w`.

A 68000 or 68010 can encode only a signed byte displacement with an index
register. Even `:w` and `:l` use that byte and out-of-range values fail.
Without an index register, a known displacement marked `:l` can use the
16-bit field if it fits.

The CPU32 lookup instructions `tblu`, `tblun`, `tbls` and `tblsn` accept
byte, word and long sizes with a register pair or a memory operand.

### ColdFire

| Target | Baseline | Optional units selected |
|---|---|---|
| `cfv2` | MCF5206 | Base ISA A |
| `cfv3` | MCF5329 | EMAC and hardware divide |
| `cfv4` | GNU V4 | MAC and hardware divide |
| `cfv4e` | GNU V4e | EMAC, FPU and hardware divide |

Select a part such as `mcf5206e`, `mcf5307` or `mcf5475` to match its
control registers and optional units. The [CPU table](../src/arch/m68k/table.rs)
lists part numbers and the architecture names `isaa`, `isaaplus`, `isab`
and `isac`. Options include `mac`, `emac`, `div`, `usp` and `float`.
`no-mac` disables both MAC and EMAC.

```asm
        mac.w d1.u,d2.l,acc3
        msac.l d1,a2,-(a4),d5,acc0
        move.l accext01,d2
        movclr.l acc2,d2
```

ColdFire encodes `add.l` and `sub.l` with an immediate and a memory
destination using `addq.l` and `subq.l`. The immediate must be a known
constant from 1 through 8. The explicit `addi.l` and `subi.l` instructions
require a data register destination, as in GNU as 2.47. When a regular
instruction is available, rsasm preserves its encoding.

Use an EMAC part for the four accumulators and their extension registers.
For GNU syntax the half-register suffix attaches directly to its name,
for example `macw %d1u,%a2l,(%a4),%d5,%acc3`. The [ColdFire Programmer’s Reference Manual](https://www.nxp.com/docs/en/reference-manual/CFPRM.pdf),
revision 3, pages 6-6 and 6-7, specifies that parallel loads invert the
low accumulator-select bit in the opcode. Bits 7 and 6 in the extension
word select register halves for word operands. rsasm clears both for
long operands. For V4e, select `no-div` to disable hardware divide.

The four dual-accumulator operations require EMAC revision B. Chapter 6
of the manual defines them separately from the original EMAC. The two
destinations can independently add or subtract the scaled product.

```asm
        maaac.l d1,d2,acc1,acc3
        masac.w a0.u,d3.l,<<,acc2,acc0
        msaac.w d5.l,a4.u,>>,acc3,acc1
        mssac.l a6,a7,acc0,acc2
```

Following the manual's instruction summary, rsasm assumes revision B on
ISA C parts with EMAC, such as `mcf54451`. Check the unit revision for your
hardware. Use `,emac-b` to enable it explicitly or `,no-emac-b` to disable
dual accumulation while keeping the other EMAC operations. For example,
`-a mcf54451,no-emac-b` accepts `mac.l d1,d2,acc3` and rejects `maaac.l`.
vasm 2.0f accepts dual accumulation on earlier EMAC profiles as well.

### Apollo AC68080

`68080`, `ac68080` and `apollo68080` select the common 68040, 68060 and
6888x operations, the 68060 `movec` register set and the following additions.

* The [Apollo guide](apollo.md) covers the extra `movec` controls and
  `touch` cache prefetch, including version-specific counters.
* Scalar operations include `movex`, `abs`, `min`, `max`, `perm`, `mov3q`,
  `moviw`, `addiw`, `cmpiw`, `andn`, `extub` and `extuw`.
* Core 12898 extends [long multiply and divide](apollo.md#long-multiply-and-divide)
  to E registers, including both halves of a register pair.
* Recent cores add [multiply and accumulate](apollo.md#multiply-and-accumulate)
  and [data transfers](apollo.md#data-transfers-on-newer-cores) including
  `moveh`, `movs`, `movz`, `move2` and `movz2`. [Block transfers](apollo.md#block-transfers)
  include clears, moves, masked copies and counted copies.
* [Extended short branches and long loop counters](apollo.md#branches-and-loops)
  include `bcc.s+`, `dbcc.l` and `fdbcc.l`.
* AMMX uses `d0`–`d7` and `e0`–`e23`. It includes loads, stores, masked
  stores, packing, packed byte and word arithmetic, unsigned saturation,
  comparisons, minimum and maximum, logical operations, shifts and `vperm`.
  The [AMMX guide](apollo.md#ammx-registers-and-groups) explains
  butterflies, transpose, register ranges and graphics operations.
* [Direct E registers](apollo.md#scalar-register-banking) work on selected
  scalar moves, arithmetic, logic, bit fields, loop counters, shifts and
  rotates. Select `68080,nea` for the
  [core 12898 register fields](apollo.md#core-12898-register-fields)
  in `move` and `movex`. B registers work as AMMX memory bases and with
  `movea.l`, `move.l`, `lea` and selected arithmetic and logic forms.
  Select `68080,legacy-b` for [earlier B-register encodings](apollo.md#earlier-b-register-encodings).
* Floating-point instructions accept E registers on selected unary and
  binary operations. See [floating-point conversions](apollo.md#floating-point-conversions)
  for `fmove.d`, `fmove.x`, `floadi`, `fstorei`, `fmoverz` and `fmoveurz`.
  A separate result register is available for `fadd`, `fsub`, `fmul` and
  `fdiv`, their `fs` and `fd` variants, `fsglmul` and `fsgldiv`.
  [Experimental ApolloFPU encodings](apollo.md#experimental-apollofpu-encodings)
  require an explicit option because the manual warns of a Line-F exception.

```asm
        move.l d1,e3
        lea 4(a0),b2
        fadd.x e0,e7,e8
        fmove.d e9,d3
        load.q (a0)+,e0
        paddw e0,e1,e2
        store.q e2,(a1)+
        vperm #$12345678,e8,e9,e10
```

See the [texture guide](apollo.md#texture-access) for the two `tex`
formats and `rex`. [Integer three-operand shorthand](apollo.md#integer-three-operand-shorthand)
uses a move and an operation, which the core may fuse. See the [Apollo Core reference](https://wiki.apollo-computer.com/doku.php?id=apollo_core:start)
and the [encoding tests](../tests/classic_apollo.rs).

## POWER and PowerPC

Use `-a` to select a processor directly. Within PowerPC, `--mcpu`,
`--march`, `.machine`, `.arch` and `.cpu` select a processor dialect.
For example, `-a ppc405` and `-a powerpc --mcpu=405` select the same
instruction set. These profiles follow the GNU assembler's CPU groups.
The generic `powerpc` and `powerpc64` targets retain their broader tables.

| Target | Dialect or representative operation |
|---|---|
| `power`, `power2` | Original POWER mnemonics such as `a`, `doz` and `cal` |
| `ppc403`, `ppc405` | 40x control registers and 405 multiply operations |
| `ppc440`, `ppc460` | Shared 440 Book E dialect |
| `ppc601` | 601 with POWER compatibility operations |
| `ppc603`, `ppc604` | Shared classic 32-bit PowerPC instruction set |
| `ppc620` | 64-bit target including `ld` and `std` |
| `ppc750`, `ppc750cl` | 7xx, with paired singles on 750CL |
| `ppc7400`, `ppc7450` | 7xxx with AltiVec |
| `ppc860` | 8xx with model-specific special registers |
| `booke`, `e300` | Book E and e300 dialects |
| `e500`, `e500mc` | e500 with SPE and embedded floating point, e500mc without SPE |
| `ppcvle` | [VLE instructions, relocations and examples](powerpc-vle.md) |

Family names `ppc40x`, `ppc6xx`, `ppc7xx` and `ppc7xxx` select the 403,
603, 750 and 7400 respectively. Choose `-a ppc620` for a 64-bit 620
object. CPU options alone keep the existing object format and width.

Use `.machine push` to save the current processor before switching to
another one. A matching `.machine pop` restores the previous choice.
The stack allows 100 nested selections, matching GNU as. Switching
to another architecture clears the stack.

For SPE memory instructions the displacement is in bytes. A doubleword
load such as `evldd 6,24(7)` uses a five-bit scaled field and accepts
multiples of eight from 0 through 248.

On conditional branches, append `+` for likely taken or `-` for likely
fall-through. Leave a space before a signed displacement, as in
`beq+ -8`. For the [classic PowerPC prediction bit](https://www.nxp.com/docs/en/user-guide/BOOK_EUM.pdf#page=65)
rsasm uses the sign of the final displacement. Unresolved targets get
the forward prediction and the ordinary `REL14` or `ADDR14` relocation,
as in GNU as. The generic PowerPC targets and `e500mc` use the newer
two-bit prediction, independent of the branch direction. The original
`power` and `power2` targets reject prediction suffixes. Branches to LR
or CTR accept the optional BH field, as in `beqctr+ cr2,1`.

### PowerPC ELF relocations

Use `lwz 3,item@sda21(0)` to let the linker choose the base register for
a symbol in `.sdata`, `.sdata2` or a zero-based small data section.
The [PowerPC embedded ABI](https://www.nxp.com/docs/en/application-note/PPCEABI.pdf#page=24)
also defines `@sdarel`, `@sda2rel`, `@sdai16`, `@sda2i16`, `@relsda`
and negated symbol addresses (`@naddr16`, `@naddr@l`, `@naddr@h` and
`@naddr@ha`). These require ELF32.

Both ELF classes accept `@sectoff` for an offset in the output section
and the `@l`, `@h` and `@ha` halves of `@sectoff` and `@plt`. For a
PowerPC64 DS-form load or store use `@sectoff`, `@sectoff@l` or `@plt@l`.
Small data, section and PLT entry references need a linker.

On PowerPC64 a relative `b` or `bl` can take `@notoc`, including
`bl __tls_get_addr@notoc(item@tlsgd)`. Generic 64-bit targets use
the POWER10 relocation, as in GNU as with `-mpower10`. Earlier CPUs
use the POWER9-compatible stub relocation. The POWER10 prefixed
loads also accept `pld 3,item@got@dtprel@pcrel(0),1`.

## Verification

The integration tests include known encodings, CPU rejection cases and
relocation checks. The references are GNU binutils 2.47 and vasm 2.0f.
vasm's ARMv2 selector checks the compatible ARMv1 example. Its Thumb
syntax omits the flag-setting suffix, so the Thumb example has separate
spellings. For Motorola syntax the comparison disables instruction
substitutions with `-no-opt`.

```sh
cargo test --test classic_x86 --test classic_arm --test classic_powerpc \
  --test classic_coldfire --test classic_apollo
vasmm68k_mot -quiet -Fbin -m68080 -no-opt -o reference.bin tools/vasm-check/cases/68080.s
rsasm -a 68080 -f bin -o actual.bin tools/vasm-check/cases/68080.s
cmp reference.bin actual.bin
```
