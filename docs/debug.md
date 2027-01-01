# Debug information

[Documentation](README.md) · [Project overview](../README.md)

`.file N "name"` (with a directory and `md5` in DWARF 5) and `.loc` with all of
its options, `view` included, write `.debug_line` and `.debug_line_str`; the
`.cfi_*` directives write `.eh_frame`, `.debug_frame` or
[x86-64 SFrame](#x86-64-sframe), as `.cfi_sections` says.
Where the source brings no `.debug_info`, the compilation unit an
assembler makes up for the table is written too. `-g` (or `--gdwarf-<n>`)
instead describes the assembly source: a row for each instruction, at its
line, and a unit naming the file.

GCC often names the main source twice with `.file 0` and `.file 1`.
Both numbers remain usable by `.loc`, including on AArch64. A GNU
`.loc` with `view` emits a row immediately. At one address the first row
has view zero and each subsequent row increments it. Use `view symbol` to
save the number, `view 0` to check it, or `view -0` to reset it.

Numbered `.file` declarations can appear out of order. Define a file
before its first `.loc` and fill every slot from 1 through the largest
file number before the line table is written. File 0 is optional and
selects DWARF 5. File numbers, lines, columns, ISA numbers and
discriminators are unsigned 32-bit values.

By default the assembler writes DWARF32 even on 64-bit targets. Use
`--dwarf64` (also `-dwarf64`, `-gdwarf64` or `Options::with_dwarf64(true)`)
for eight-byte section offsets and extended unit lengths in generated
debug sections. This requires 64-bit ELF or Mach-O and DWARF version 3
or newer. The format switch leaves address sizes and `.eh_frame` alone.
Combine it with `-g` or `--gdwarf-5` to describe the assembly source itself.
`-g` normally selects version 2 on GNU targets and selects version 3
with `--dwarf64`. The corresponding `--dwarf32` switch restores the default.

## One ELF line program per code section

Use `--gdwarf-sections` or `Options::with_dwarf_sections(true)` to let
GNU ld discard the source rows for sections removed by `--gc-sections`.
Supply `.file` and `.loc` directives or enable source rows with `-g`.
This x86-64 Linux example keeps the three rows for `_start` and drops
the row for `unused`.

```sh
rsasm -a x86-64 -g --gdwarf-sections -o start.o - <<'ASM'
.globl _start
_start:
    mov $60,%eax
    xor %edi,%edi
    syscall
.section .text.unused,"ax"
unused: ret
ASM
ld --gc-sections -e _start -o start start.o
readelf -wL start
```

The shared header and the ordinary `.text` rows stay in `.debug_line`.
The `.text.unused` rows go in `.debug_line.text.unused`. A relocation
against the empty `.debug_line_end` section supplies the final length.
Unlike GNU as 2.47, rsasm also puts each COMDAT function's line program
and relocations in the function's group. That way discarding a duplicate
function removes its rows even when garbage collection is off.

Inspect the finished program for a complete table. Both GNU ld and
`rsasm --link` merge the fragments. A custom linker script needs the
rule `.debug_line 0 : { *(.debug_line .debug_line.* .debug_line_end) }`.
LLD 20 leaves the fragments separate by default. With that rule it can
merge the table, but warns about the PC-relative length and can retain
rows at address zero for discarded code outside COMDAT groups.

## Reproducible source paths

Use `--debug-prefix-map OLD=NEW` or `--debug-prefix-map=OLD=NEW` to replace
a directory prefix in generated DWARF, including the compilation directory
and the line table. For example, `rsasm -a x86-64 -g --debug-prefix-map "$PWD"=. main.s`
records the working directory as `.`. The last matching prefix applies once.
Matching is textual and can end within a directory name. If `OLD=` removes
an entire directory name, rsasm records `.` to keep source names relative
and preserve the file table in DWARF 2 through 4. The option leaves
file lookup, diagnostics and source-supplied debug bytes unchanged.
Library callers can repeat `Options::with_debug_prefix_map(old, new)`.

## DWARF 5 name lookup

Use `--debug-names` or `Options::with_debug_names(true)` to describe the
assembly source in DWARF 5 and build a `.debug_names` index for each
generated unit with named code. Debuggers use the index to find labels and
subprograms by name. Private labels are omitted. On GNU targets, a sized
`@function` symbol gets a subprogram entry and other named code labels get
label entries. On LLVM targets, the index follows the existing label
entries. A source-supplied `.debug_info` unit stays under the source's
control.

## DWARF 5 macro information

`--debug-macro` (also `-g3` or `Options::with_debug_macro(true)`) describes
the assembly source in DWARF 5 and records `.macro`, `.purgem` and
`.include` in `.debug_macro`. The generated compilation unit points to its
macro records with `DW_AT_macros`. Nested includes have their own file
numbers, even for include files containing only macro definitions. The
records contain the parameter list and unexpanded macro body. This option
applies to assembler macros, excluding separate preprocessors such as NASM
`%define`. A numbered `.file` switches off assembly source generation.

For example, to inspect both the name index and macro records, run

```sh
rsasm -a x86-64 --debug-names --debug-macro -o example.o example.s
llvm-dwarfdump --debug-names --debug-macro example.o
```

## ELF debug compression

Use `--compress-debug-sections` for zlib compression of ELF debug sections.
`--compress-debug-sections=zlib` and `=zlib-gabi` select the same
`SHF_COMPRESSED` format. Choose `=zstd` for Zstandard, or `=zlib-gnu` for
older tools that read `.zdebug_*` sections. `--nocompress-debug-sections`
or `=none` restores the uncompressed default.

The assembler only compresses a section when the result including its
header is smaller. Relocation offsets still refer to the original bytes.
Both generated and source-supplied `.debug_*` sections are eligible.
Allocated sections such as `.eh_frame` and sections without file contents
stay unchanged. With `--link`, compression runs after relocation.

The default Cargo feature `compression` uses qld's Rust codecs and works
independently of the `link` feature. Library callers can select
`assembler::DebugCompression` through `Options::with_debug_compression` on
either the assembler or linker. `Assembler::section_bytes` always returns
the uncompressed bytes.

## Target conventions

The two references agree on the formats and disagree on nearly everything
inside them, so each target follows the one that checks its encodings: GNU as
for x86, m68k, SuperH, RX, RL78, V850, AVR and MSP430, and llvm-mc for the rest. That
decides, among other things, the default version (3 for GNU as, 4 for
llvm-mc, 5 for either once a `.file 0` appears), how a path splits into a
directory, whether a column carries over to the next `.loc`, which directives
end a pending `.loc`, how CIEs are shared, and how padding and relocations are
written. Each backend supplies its DWARF register numbers and names, return
address column, alignment factors, initial instructions and FDE encoding.
RX, RL78 and V850 refuse `.cfi_*`. The [MSP430 small model](msp430.md#call-frame-information)
accepts Clang's call frame directives and uses LLVM's initial register rules.
For `-g`,
GNU as places an instruction from a macro on the line that called it, one
from `.rept` or `.irp` on its line in the block, and one from an included file
on its line there; llvm-mc puts every instruction in the main file at the
outermost line that expanded it, and describes each label as well.

Which of the two that is depends on the object format as well, since for some
formats only one of them writes anything: GNU as for mingw writes x86's PE
objects and llvm-mc writes ARM64's, and llvm-mc alone writes Mach-O. So
x86-64's DWARF is GNU as's in an ELF or a PE object and llvm-mc's in a Mach-O
one.

The sections go wherever the format puts them, and so does the work a
relocation would otherwise do. ELF and PE/COFF keep DWARF's own names;
PE/COFF gives each section the characteristics the mingw assembler gives it,
`IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_DISCARDABLE |
IMAGE_SCN_MEM_READ`, and writes an offset from one of them into another as
`IMAGE_REL_*_SECREL`, which is the relocation COFF has for an offset within a
section. A Mach-O object gathers them into a `__DWARF` segment
(`__debug_line`, `__debug_line_str`, `__debug_info`, `__debug_abbrev`,
`__debug_str`, `__debug_aranges`, `__debug_ranges`, `__debug_rnglists` and
`__debug_frame`, `__debug_names` and `__debug_macro`, each marked `S_ATTR_DEBUG`) and puts the frame table in
`__TEXT,__eh_frame`, with the compact unwind table beside it on arm64 (see
[Compact unwind](macho.md#compact-unwind)), and needs far fewer relocations than
either format: every section in the object already has an address there, so an
offset into another debugging section is a number, and on x86-64 an FDE's
address and its language-specific data area are distances the assembler works
out. What is left is the addresses of code, which name the section they are in
rather than the function, since a debugger reads a debugging section expecting
the values in it to be filled in already; on arm64, where every relocation
has to name a symbol, an FDE's address is instead the difference of the
function and the field, a `SUBTRACTOR` pair. The CIE moves with the format
too: GNU as numbers the return address column 32 in a PE object on x86-64
rather than the psABI's 16, llvm-mc gives an FDE in a PE object a plain
pointer where ELF has a four-byte PC-relative one and a pointer-sized
PC-relative one in a Mach-O object, Darwin reaches the personality routine
through the GOT whatever the encoding byte says, and an AArch64 CIE's data
alignment is -8 there against ELF's -4, since Darwin alone gives
`CalleeSaveStackSlotSize` the width a saved register really has.

A relaxing linker may change the distance between labels. On MSP430 the
linker fills in 16-bit fields for line table advances. Frame lengths and
advances across branches that can grow or shrink use 32-bit differences.
On RISC-V only the advances whose span the linker may shorten need
relocations, and the frame tables follow the same rule. An
advance left to the linker keeps its `DW_CFA_advance_loc` opcode and has the
bits beside it set by an `R_RISCV_SET6`, `SET8`, `SET16` or `SET32`, and the
range an FDE or `.debug_aranges` records is an `R_RISCV_ADD`/`R_RISCV_SUB`
pair.

On [AVR](avr.md), fixed line advances, frame lengths and address range
lengths carry `R_AVR_DIFF*` relocations so GNU ld can update the byte
counts when it shortens instructions. The assembler starts a new
address for line advances larger than 32,767 bytes because the linker
interprets `R_AVR_DIFF16` as a signed value. When a frame rule follows a
call or jump that can shrink, the frame tables count bytes and mark
the affected `DW_CFA_advance_loc4` distances for the linker. For code
that can shrink, generated DWARF 4 and 5 units use relocated end
addresses for `DW_AT_high_pc` and range lists. This lets the linker
adjust both ends without changing the size of a variable-length field.

Four differences remain:

- GNU as gives a `view -0` row an address of its own wherever its frag
  obstack happened to start a new chunk, which depends on the host's memory
  allocation; rsasm does so only where the row is at the address of the one
  before, which is when the view count needs it.
- On RL78, GNU as leaves every distance in the line table to the linker as a
  stack of relocation operations; rsasm writes the distances, which are final
  since it lays out the section itself.
- For `-g` on llvm-mc's targets, llvm-mc numbers the last statement of an
  included file against the file that included it, reading past that file's
  buffer; rsasm gives its line in the included file.
- `-g` writes DWARF into a PE object. GNU as for mingw writes STABS there
  unless `--gdwarf-<n>` asks for DWARF, and rsasm has no STABS to write.

The producer named in the unit is `rsasm` and its version, or the value of
`DEBUG_PRODUCER`, which llvm-mc also reads.

A Windows object can carry CodeView instead, which is the format MSVC's
toolchain reads and not a dialect of DWARF: the `.cv_*` directives write
subsections of a `.debug$S` stream, with a string table and file checksums of
their own. See [PE/COFF](coff.md).

## Call frame directives

Use `--gdwarf-cie-version=1`, `=3` or `=4` to select the common information
entry (CIE) version in both `.eh_frame` and `.debug_frame`. Library callers
can use `Options::with_dwarf_cie_version(4)`. Version 1 limits the return
address register to 255. Versions 3 and 4 use an unsigned LEB128 column
number. Version 4 also records the target address size. On 32-bit targets
rsasm writes 4 in this field, where GNU as 2.47 writes 8.

The option leaves source debugging off unless requested separately.
It raises the current DWARF version to at least 3 or 4 for the corresponding
CIE version. A later `-g` or `--gdwarf-<n>` resets the line and unit version
while preserving the CIE choice. For example, use
`--gdwarf-cie-version=4 --gdwarf-3` for version 4 CIEs with DWARF 3 lines.

`.cfi_startproc` and `.cfi_endproc` delimit one procedure in the same
section and numbered subsection. Switching sections suspends the current
frame. You can describe a different procedure there and then return to
finish the original procedure. The absolute counter used by `.struct`
has no code section for a frame.

Each `.cfi_restore_state` needs a matching `.cfi_remember_state` in that
procedure. Register save offsets must be exact multiples of the CIE data
alignment factor after resolving relative offsets. For example, an
x86-64 save at CFA minus 16 is representable, while CFA minus 12 is not.
The same check applies to negative CFA offsets in GNU-style frame tables.
These checks prevent rounding a stack location during encoding.

Use `.cfi_sections .eh_frame` for runtime unwind information or
`.cfi_sections .debug_frame` for a debugger. To write both for every
procedure, put `.cfi_sections .eh_frame, .debug_frame` before the first
`.cfi_startproc`.

On GNU-style targets each procedure starts with the sections selected by
the current directive and every earlier procedure. You can add debugger
information starting with a later procedure. Choose the runtime unwind
format before the first procedure. The GNU MIPS compact format follows
these rules too. LLVM-style targets use the last selection for all frames.

Register operands accept a target register name or an absolute expression
for its DWARF number. For example, after `.set FRAME_REG, 6` the x86-64
directive `.cfi_offset FRAME_REG, -16` describes a saved `%rbp`. Register
names take priority over a symbol with the same name.

Most directives describe a register rule or change the canonical frame
address (CFA). A few describe the frame table itself.

- `.cfi_personality encoding, address` and `.cfi_lsda encoding, address`
  provide the handler and language-specific data pointers. A PC-relative
  encoding needs a symbol or local label, optionally with a constant
  addend. Encoding `0xff` omits the pointer and takes no address.
- `.cfi_label name` defines a symbol at the current frame instruction,
  immediately after any advance to the current code location. Use this
  with one frame section, since writing both would define the name twice.
- `.cfi_escape` writes a list of byte expressions, including label
  differences and relocatable symbols. Use `data2(expr)`, `data4(expr)`
  or `data8(expr)` for wider fields in target byte order. The four- and
  eight-byte forms require an address size at least as wide as the field.
  Use `addr(expr)` to follow the ABI, including four-byte x32 pointers.
  Use `uleb128(expr)` or `sleb128(expr)` for constants or distances
  between labels in the same section. For example, `.cfi_escape 0x2e,
  uleb128(end-start)` encodes a GNU argument size. The distance reflects
  the final instruction sizes. On RISC-V, a distance that can change at
  link time needs the unsigned form so the linker can adjust it.
- `.cfi_val_encoded_addr register, encoding, address` emits a
  `DW_CFA_val_expression`. An encoding of zero uses `DW_OP_addr`.
  Other fixed-width absolute and PC-relative encodings use
  `DW_OP_GNU_encoded_addr`. A PC-relative address needs a symbol.
- `.cfi_llvm_def_aspace_cfa register, offset, space` specifies the LLVM
  address space for a CFA rule. Relative rules follow the updated offset.
- On AArch64, `.cfi_b_key_frame` and `.cfi_mte_tagged_frame` mark the
  common information entry with `B` and `G`. Use
  `.cfi_negate_ra_state_with_pc` for a return address signed with the PC.

### x86-64 SFrame

Use `--gsframe` to add a compact stack trace table to an x86-64 ELF64
object. The assembler reads the same call frame directives that describe
the procedure to DWARF. It needs a `.cfi_startproc` and `.cfi_endproc`
pair for each procedure. The option leaves source debugging and the
choice of DWARF frame sections unchanged.

This example uses GNU binutils with SFrame version 3 support.

```sh
rsasm -a x86-64 --gsframe -o frames.o - <<'ASM'
        .globl _start
_start:
        .cfi_startproc
        .cfi_undefined %rip
        call work
        mov $60,%eax
        xor %edi,%edi
        syscall
        .cfi_endproc
work:
        .cfi_startproc
        push %rbp
        .cfi_adjust_cfa_offset 8
        .cfi_offset %rbp,-16
        mov %rsp,%rbp
        .cfi_def_cfa_register %rbp
        leave
        .cfi_def_cfa %rsp,8
        .cfi_restore %rbp
        ret
        .cfi_endproc
ASM
ld -o frames frames.o
readelf --sframe frames
```

The `work` rows track the stack pointer, the saved frame pointer and the
return to the original stack. The undefined return address at `_start`
ends a stack trace. GNU ld resolves the PC-relative function starts,
merges the tables and creates a `PT_GNU_SFRAME` program header.
The built-in `--link` rejects SFrame objects because qld lacks this step.

To request both tables in source, put `.cfi_sections .eh_frame, .sframe`
before the first procedure. Use `.cfi_sections .sframe` alone to omit
DWARF frames. When any procedure starts with SFrame selected, the table
covers earlier procedures too. `--gsframe`, `--gsframe=yes` and
`--gsframe-3` force generation. `--gsframe=no` suppresses it even when
requested in source. The last switch wins. Library callers can use
`Options::with_sframe(true)` or `Options::with_sframe(false)`.

Version 3 includes flexible rules for register-based saves, nonstandard
CFA bases and GCC's frame-pointer-based stack realignment expressions.
Arbitrary DWARF expressions, nonstandard return columns, undefined
stack or frame pointers and offsets outside the signed 32-bit range
cannot be translated. rsasm warns and omits those procedures from
`.sframe`, retaining the marker for a signal trampoline. Any requested
DWARF frames remain available. Use `--fatal-warnings` to require a
successful translation for each procedure.

### MIPS compact exception tables

Select `.cfi_sections .eh_frame_entry` before the first procedure to emit
GNU MIPS compact unwind records in ELF. Add `, .debug_frame` for a normal
DWARF frame table as well.

```asm
        .cfi_sections .eh_frame_entry
        .text
f:
        .cfi_startproc
        .cfi_fde_data
        nop
        .cfi_endproc
```

`.cfi_fde_data` takes a comma-separated list of compact unwind opcode
bytes. An empty list describes a procedure that requires no unwind steps.
Up to three bytes fit directly in the index when there is no personality
pointer or language-specific data area (LSDA). Longer programs go into
`.gnu_extab`. The standard personality indices for extended programs
are 1, 2 and 3, selected with `.cfi_personality_id`.

To place an LSDA immediately after the program, declare `.cfi_lsda` in
the procedure and write `.cfi_inline_lsda` after `.cfi_endproc`, followed
by the LSDA label and data. An optional alignment exponent works like
`.p2align`. Switch back to the code section after the data. Procedures
without `.cfi_fde_data` or with a separate LSDA get a reference to a
conventional `.eh_frame` entry.
