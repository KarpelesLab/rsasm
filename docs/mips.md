# MIPS

[Documentation](README.md) · [ELF](elf.md) · [Target overview](architectures.md)

## Select the ABI

| ABI | Big endian | Little endian | Integer registers | Pointers | ELF relocations |
|---|---|---|---|---|---|
| o32 | `mips` | `mipsel` | 32 bits | 32 bits | ELF32 REL |
| n32 | `mipsn32` | `mipsn32el` | 64 bits | 32 bits | ELF32 RELA |
| n64 | `mips64` | `mips64el` | 64 bits | 64 bits | ELF64 RELA |

Pass one of these names to `-a` or Rust's `arch::lookup`. On the command
line, `-mabi=32`, `-mabi=n32` and `-mabi=64` override a MIPS target's ABI
while preserving its byte order. The short forms are `-32`, `-n32` and
`-64`. A triple ending in `abin32` selects n32.

For example, these commands select the same ABI, byte order and ISA.

```sh
rsasm -a mipsn32el -march=mips64r2 -o example.o example.s
rsasm -a mips64el-linux-gnuabin32 -mips64r2 -o example.o example.s
rsasm -a mipsel -mabi=n32 -mips64r2 -o example.o example.s
```

n32 and n64 use registers 8 through 11 for `$a4` through `$a7`.
The temporary names `$t0` through `$t3` select registers 12 through 15.
In o32 those eight registers are `$t0` through `$t7`.

GNU syntax accepts dollar-prefixed labels and assignments such as
`$BB0_1:` and `$func_begin0 = $tmp0`. In o32, ELF output omits local
dollar names unless a relocation needs them or you use `--keep-locals`.
The n32 and n64 ABIs retain these names.

## Absolute field alignment

In a GNU `.struct` or `.offset` layout, `.half`, `.word`, `.dword` and
`.octa` align the field to its width. Labels immediately before the
field follow it to the aligned offset. Use `.2byte`, `.4byte` or `.8byte`
to reserve one unaligned field. Use `.align 0` for a packed layout until
the next section change or positive `.align`.

## Select the instruction set

Use `-march=`, `-mcpu=` or the corresponding GNU short option, such as
`-mips32r2`. Supported ISA names include `mips1` through `mips5`, `mips32`
and `mips64`, with suffixes `r1`, `r2`, `r3`, `r5` and `r6` for the last
two. n32 and n64 require an ISA with 64-bit registers. Under o32 a 64-bit
ISA sets `EF_MIPS_32BITMODE` and keeps word-sized addresses.

An explicit ISA selects the encoding where a mnemonic changed between
releases. For example, MIPS I uses `multu` and `mflo` for `mul`. MIPS32
uses the SPECIAL2 opcode and release 6 uses the three-register SPECIAL
opcode. Release 6 also changes `jr`, `div`, `ll`, `sc` and the leading-bit
count instructions. It removes many older instructions, including
HI/LO transfers and likely branches. rsasm diagnoses incompatible
instructions. A bare target uses the release 1 profile with one
compatibility exception, `rdhwr`. Use an explicit ISA to check that
instruction's availability.

The source can select its file ISA and floating-point ABI with `.module`
before the first instruction or `.set` option. Both `.module mips32r2`
and `.module arch=mips32r2` set the ELF flags and `.MIPS.abiflags`.
Use `.set push` and `.set pop` around local changes that should leave
the file's ABI requirements unchanged.

```asm
.module mips32r2
.set noreorder
.text
.globl read_count
read_count:
    .set push
    .set noat
    rdhwr $2, $2
    .set pop
    jr $31
    nop
```

`.set mips0` restores the module ISA. `.set noat` prohibits macro
expansions that need `$at` as a temporary. `.set nomacro` requests a
warning for multi-instruction expansions. Write the delay slot explicitly.
A compiler can restore `.set reorder` between functions. Select
`.set noreorder` again before the next instruction. rsasm reports an
error for instructions that would require delay-slot scheduling.

## GNU function metadata

Use `.ent name` and `.end name` to delimit a function. The latter records
its size and allows the next function to follow in the same source file.
Use `.aent` for an alternate entry point. An ELF object includes one
32-byte `.pdr` record per completed procedure with an `R_MIPS_32`
relocation for the entry point. The format is the same across the ABIs.

```asm
.ent read_word
read_word:
    .frame $sp,0,$ra
    .mask 0,0
    .fmask 0,0
    .set noreorder
    jr $ra
    lw $2,0($4)
    .set reorder
.end read_word
```

`.frame` identifies the frame register, frame size and return address
register. `.mask` and `.fmask` each supply a saved-register bit mask and
a byte offset for general-purpose or floating-point registers. Use
`readelf -Wr -x .pdr file.o` to inspect the records and relocations.

## Floating point and extensions

`.module` accepts `fp=32`, `fp=64`, `fp=xx`, `hardfloat`, `softfloat`,
`singlefloat`, `doublefloat`, `oddspreg` and `nooddspreg`. The command-line
equivalents include `-mfp32`, `-mfp64`, `-mfpxx`, `-mhard-float`,
`-msoft-float`, `-msingle-float`, `-mdouble-float`, `-modd-spreg` and
`-mno-odd-spreg`. `.nan 2008` sets the NaN2008 ELF flag. Release 6
selects this mode automatically and rejects `.nan legacy`.

The assembler records the floating-point ABI in both `.MIPS.abiflags`
and GNU attribute 4. An explicit `.gnu_attribute 4, value` overrides
both. Zero suppresses the GNU tag. The default o32 profile accepts
`.module fp=64` like llvm-mc. Use `mips32r2` or a later ISA for
compatibility with GNU as. n32 and n64 require 64-bit floating-point
registers for hard float.

`.module crc` and `.module ginv` enable CRC and global invalidation
instructions. Other recognized extension declarations include `dsp`,
`dspr2`, `dspr3`, `eva`, `mcu`, `mdmx`, `mips3d`, `mt`, `smartmips`,
`virt`, `msa`, `xpa`, `loongson-mmi`, `loongson-cam`, `loongson-ext`
and `loongson-ext2`. These declarations set ABI requirements for the
object. Support for their instruction sets is incomplete. The `no`
prefix clears an extension. Local `.set` selections follow the CPU stack.
MIPS16 and microMIPS instruction encodings are unsupported.

## Addresses and calls

Use `li` for a word and `dli` for a doubleword constant. In absolute n64
code, `la` and `dla` use `%highest`, `%higher`, `%hi` and `%lo` for full
addresses. They can use a single register under `.set noat`.

`-KPIC`, `-fPIC`, `.abicalls` and `.option pic2` select small-GOT
position-independent code. `.option pic0` disables it. The `jal symbol`
macro loads `$t9` and calls through it. In o32 an active `.cprestore`
also generates a delay-slot `nop` and reloads `$gp`. An explicit
`jalr` leaves both to the source. For more on the global pointer,
composite relocations and thread-local storage, see
[addressing and relocations](architectures.md#addressing-relocation-and-storage).

Check object metadata with `llvm-readelf -h -A -r example.o`. A composite
n32 relocation uses consecutive ELF32 RELA entries at the same offset.
Only the first names the symbol and addend. n64 packs up to three
relocation types into one entry. See the
[LLVM](../tools/mc-diff/mipsn32-relocs.txt) and
[GNU](../tools/xas-diff/mips-abi-relocs.txt) comparison sources for examples.
