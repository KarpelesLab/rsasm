# PE/COFF

[Documentation](README.md) · [Project overview](../README.md)

`-f coff` writes a Windows object file for the target: an AMD64 object for
`x86-64`, I386 for `i386` and ARM64 for `aarch64`. `-f win64` and `-f win32`
are NASM's names for the same thing, and choose `x86-64` or `i386` when `-a`
does not:

```console
$ rsasm -f win64 -o hello.obj hello.s     # then link.exe, lld-link or mingw ld
```

Objects with more than 65,279 sections automatically use the BigObj format,
which extends section numbers to 32 bits. For smaller objects you can force
this format with `-mbig-obj` or the library method
`Options::with_coff_bigobj(true)`. The switch applies to all three machines.
File offsets remain 32 bits in either format.

When linking with MinGW GNU ld, use `-mbig-obj` above 32,767 sections.
Binutils 2.47 reads standard COFF section numbers as signed 16-bit values.
LLVM and the built-in linker accept the full standard range.

What the source can say:

- sections with `.section name,"flags"`, in llvm-mc's reading of the flag
  letters (`x`, `r`, `d`, `w`, `b`, `n`, `s`, `y`, `i`, `D`), `$`-grouped
  names such as `.text$mn` and `.CRT$XCU`, and COMDATs: `.section
  name,"flags",<selection>,<symbol>` with `discard`, `one_only`, `same_size`,
  `same_contents`, `associative`, `largest` or `newest`, and `.linkonce`.
  Sections of one name told apart by their COMDAT symbol stay apart, as a
  compiler's one `.rdata` per folded constant needs
- Clang's `.section .CRT$XCU,"dr",unique,0` syntax. An ID distinguishes
  same-named sections, and reusing the ID reopens the original section.
- `.addrsig` and `.addrsig_sym` for an LLVM address-significance table.
  Entries encode the COFF symbol indices, including the slots occupied
  by auxiliary records.
- symbols: `.def`/`.scl`/`.type`/`.endef`, `.weak` as a weak external,
  `.comm` (with its alignment as a power of two) and `.lcomm` (into `.bss`),
  absolute and `.set` symbols, `.file`, and names with `@` in them.
  With GNU syntax, double quotes preserve punctuation in names such as
  `"@feat.00"` and `"?fun@@YAHXZ"`. Write a relocation suffix outside the
  quotes, as in `.long "?fun@@YAHXZ"@IMGREL`. In `.long "sym@IMGREL"`
  the whole quoted string names a symbol.
- relocations for all three machines, with COFF's convention of keeping the
  addend in the relocated bytes: `IMAGE_REL_AMD64_ADDR64`, `ADDR32`,
  `ADDR32NB`, `REL32`, `SECTION` and `SECREL`; `IMAGE_REL_I386_DIR32`,
  `DIR32NB`, `REL32`, `SECTION` and `SECREL`; and `IMAGE_REL_ARM64_BRANCH26`,
  `BRANCH19`, `BRANCH14`, `PAGEBASE_REL21`, `REL21`, `PAGEOFFSET_12A`,
  `PAGEOFFSET_12L`, `ADDR64`, `ADDR32`, `ADDR32NB`, `REL32`, `SECTION` and
  `SECREL`, `SECREL_HIGH12A`, `SECREL_LOW12A` and `SECREL_LOW12L`.
  Use `.rva`, `@IMGREL` and NASM's `wrt ..imagebase` for image-relative
  addresses and `.secrel32` or `@SECREL32` for section offsets. Both
  require a whole four-byte field and a symbol with an optional constant
  offset. For a two-byte section index use `.secidx` or `@SECIDX` with a
  symbol alone. These relocations cannot be combined with PC-relative
  addressing.
- [Windows thread-local storage](#windows-thread-local-storage) with
  `.tls$`, x86 `@SECREL32` and ARM64 `:secrel_hi12:` and `:secrel_lo12:`
- [i386 SafeSEH](#i386-safeseh) registrations with `.safeseh` and
  four-byte COFF symbol indices with `.symidx` on all three machines
- Extended relocation counts on sections with 65,535 or more relocations.
  The first relocation stores the count including itself, and the section
  carries `IMAGE_SCN_LNK_NRELOC_OVFL`.
- x86-64 unwind data: `.seh_proc`, `.seh_pushreg`, `.seh_stackalloc`,
  `.seh_setframe`, `.seh_savereg`, `.seh_savexmm`, `.seh_pushframe`,
  `.seh_handler`, `.seh_handlerdata`, `.seh_endprologue` and `.seh_endproc`
  write `.xdata` and `.pdata`, counting the prologue from the final lengths
  of its instructions. A function outside `.text` gets a pair of its own under
  the same COFF name, and one in a COMDAT section an associative COMDAT keyed
  on that section's symbol, so that the linker keeps or drops the unwind data
  with the copy of the code it describes. Those sections are numbered after
  every section that is not associative, since MSVC's linker cannot read a
  forward reference
- [ARM64 unwind data](#arm64-unwind-data) for Windows, including packed
  frames, epilogue scopes and exception handlers.
- DWARF: `.file` and `.loc` write the `.debug_*` sections, `.cfi_*` writes
  `.eh_frame` or `.debug_frame`, and `-g` describes the source; see
  [Debug information](debug.md). A function can carry both
  descriptions at once, `.seh_*` for the Windows unwinder and `.cfi_*` for a
  DWARF one, as it can in the mingw assembler
- [CodeView](#codeview) source mappings, inline call sites and variable
  locations, plus i386 frame data for MSVC-compatible tools.

Backends describe each field with an ELF relocation number and a
`reloc::RelocClass`. The latter records computations specific to COFF,
including image-relative addresses and section offsets.
`src/output/coff/reloc.rs` translates the pair into COFF's numbering
and accounts for where each relocation measures its PC. ELF output
skips this translation.

llvm-mc is the reference: it writes COFF for all three machines, and it is
the assembler of the LLVM Windows toolchains. GNU as for mingw agrees with it
on relocations — which ones, where, of what type, against what, and what the
field holds — and on almost nothing else, so where the two differ rsasm
follows llvm-mc:

- `.text`, `.data` and `.bss` are always present and four-byte aligned, and a
  section is not padded at its end; GNU as aligns them to 16 and pads.
- Section symbols carry a checksum of the section, and there is no `.file`
  symbol unless the source has a `.file`; GNU as writes no checksum and a
  `.file` named `fake`.
- A relocation against a local label names the label, which is in the symbol
  table; GNU as names its section and puts the label's offset in the field. A
  linker reads the two the same.
- Nothing is preempted in a COFF object, so a reference to a symbol in its own
  section is resolved whatever its binding, except a call to a function
  (`.type 32`), which llvm-mc leaves to the linker for incremental linking and
  control flow guard; GNU as resolves that and relocates a call to a weak
  definition instead.
- A weak definition hides behind `.weak.<name>.default.<first global>`, where
  GNU as leaves out `.default`.
- A sign-extended 32-bit field is `IMAGE_REL_AMD64_ADDR32`, the only 32-bit
  absolute type the PE specification has; GNU as writes type 17.
- Code padding follows llvm-mc's current x86 mode. It uses up to fifteen
  bytes per instruction in 64-bit mode, one-byte `nop` instructions in
  32-bit mode and up to four bytes per instruction in 16-bit mode.
- On i386, a local label spelled with a leading `L` is private, as in
  llvm-mc's Microsoft conventions; elsewhere `.L` is.

The debugging sections are the exception: they follow whichever assembler
checks the target's DWARF in any format, which for x86 is GNU as, so an x86
PE object's `.debug_*` and `.eh_frame` are GNU as's and differ from llvm-mc's
in version, file table and CIE alike. Everything else in the object still
follows llvm-mc, and on ARM64, which mingw has no assembler for, so do the
debugging sections.

Neither reference writes `IMAGE_REL_AMD64_REL32_1` to `_5`: both measure every
PC-relative field from four bytes past it and put the difference in the field,
so rsasm does the same. Four things differ on purpose: ELF's `.type
foo,@function` is accepted and says nothing, where llvm-mc refuses it; and
three are refused where llvm-mc 22 cannot answer either, but answers with a
crash or an unhelpful diagnostic — a `.comm` alignment past 32 bytes, a
`.cv_filechecksums` whose file table has a number skipped, and a CodeView
field naming a file's place in a checksum table the source never asked for.

In NASM source the object follows NASM's COFF writer rather than llvm-mc's:
its section words (`code`, `data`, `rdata`, `bss`, `info`, `align=`) and
characteristics, only the sections the source named or filled, no
checksums, its `.file`, `.absolut` and (for i386) `@feat.00` symbols, and
relocations against a defined symbol's section.

## Windows thread-local storage

On Windows, the loader copies the image's TLS template into a block for
each thread. Put initialized bytes in `.section .tls$,"dw"` and use
`.zero` for zero-initialized variables. The linker combines the
`.tls$*` contributions. The image's runtime normally provides the TLS
directory (`_tls_used`), index (`_tls_index`) and any initialization
callbacks. An assembly-only program must provide these definitions itself.

Use the image's TLS index to select the current thread's block, then add
the variable's section-relative offset. For example, this AMD64 function
returns a thread-local integer.

```asm
.section .tls$,"dw"
.p2align 2
counter:
    .long 5
.text
.globl read_counter
read_counter:
    movl _tls_index(%rip), %eax
    movq %gs:88, %rcx
    movq (%rcx,%rax,8), %rax
    movl counter@SECREL32(%rax), %eax
    ret
```

On i386, load `__tls_index` and `%fs:__tls_array`, index the array
with a scale of four, and use `_counter@SECREL32(%eax)` for a C symbol.
The extra leading underscore is the i386 C naming convention.

On ARM64, x18 points to the thread environment block. This sequence
reads the same `counter` declaration.

```asm
    adrp x8, _tls_index
    ldr x9, [x18, #88]
    ldr w8, [x8, :lo12:_tls_index]
    ldr x8, [x9, x8, lsl #3]
    add x8, x8, :secrel_hi12:counter
    ldr w0, [x8, :secrel_lo12:counter]
    ret
```

The high part selects ADD with a twelve-bit shift. The low part can
complete the address with another ADD or supply the scaled offset of
a load or store. For example, `add x0,x8,:secrel_lo12:counter` returns
the address. Both operators supply the shift themselves. A load or store
requires an addend aligned to its access size. These are general COFF
section offsets, so they also work for symbols outside TLS sections.

See the [PE TLS directory](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#the-tls-section)
for the loader's fields. ELF thread-local operators require ELF output.

## i386 SafeSEH

Use `.safeseh symbol` to register a local or external exception handler
in an i386 object. To mark the whole object as SafeSEH compatible, set bit
zero of the absolute `@feat.00` symbol. As in llvm-mc, the source controls
this declaration. The assembler cannot tell whether the list is complete.

```asm
        .set @feat.00, 1
        .safeseh _external_handler
```

Each distinct handler contributes one 32-bit COFF symbol index to
`.sxdata`, marked `IMAGE_SCN_LNK_INFO`. The directive preserves the
current section. It diagnoses other architectures. Both `.safeseh` and
`.symidx` retain a named private label so the linker sees its exact
location. For an explicit table, `.symidx symbol` emits the same kind
of index in the current section each time it appears.

See Microsoft's [PE specification](https://learn.microsoft.com/windows/win32/debug/pe-format#the-sxdata-section)
and [SafeSEH linker documentation](https://learn.microsoft.com/cpp/build/reference/safeseh-image-has-safe-exception-handlers).

## ARM64 unwind data

Use `.seh_proc` and `.seh_endproc` to describe one ARM64 function. Each
prologue instruction needs a matching directive, including `.seh_nop` for
an instruction that leaves the stack and saved registers alone. Give
each epilogue a separate pair of markers. The return or tail branch goes
after `.seh_endepilogue`.

```asm
        .text
        .globl call_work
call_work:
        .seh_proc call_work
        stp     x29, x30, [sp, #-32]!
        .seh_save_fplr_x 32
        mov     x29, sp
        .seh_set_fp
        .seh_endprologue
        bl      work
        .seh_startepilogue
        ldp     x29, x30, [sp], #32
        .seh_save_fplr_x 32
        .seh_endepilogue
        ret
        .seh_endproc
```

The example fits in one eight-byte `.pdata` entry. A function with a
handler, multiple epilogues or a layout that needs explicit unwind codes
gets a full `.xdata` record. The assembler shares matching code sequences,
uses extended counts when needed and splits functions longer than
1,048,572 bytes into chained records without splitting an epilogue.
A COMDAT function gets associated unwind sections.

| Directive | Operands and effect |
| --- | --- |
| `.seh_stackalloc` | A positive byte count divisible by 16 |
| `.seh_set_fp`, `.seh_add_fp` | Set the frame pointer from SP, optionally adding an offset divisible by 8 |
| `.seh_save_fplr`, `.seh_save_fplr_x` | Byte offset of the x29 and LR pair |
| `.seh_save_reg`, `.seh_save_regp` | First x register and byte offset for one register or a pair |
| `.seh_save_freg`, `.seh_save_fregp` | First d register and byte offset for one register or a pair |
| `.seh_save_r19r20_x`, `.seh_save_lrpair` | Byte count for x19 and x20, or an odd register from x19 to x29 and a byte offset for a pair with LR |
| `.seh_save_next` | Continue a consecutive run of register pairs |
| `.seh_save_any_reg` | Windows 11 general save of an x, d or q register and byte offset. Use `_p`, `_x` or `_px` for pairs and pre-indexing |
| `.seh_allocz`, `.seh_save_zreg`, `.seh_save_preg` | SVE allocation or save in units of vector or predicate length |
| `.seh_pac_sign_lr` | Return-address signing |
| `.seh_trap_frame`, `.seh_pushframe`, `.seh_context`, `.seh_ec_context`, `.seh_clear_unwound_to_call` | Special machine frames and saved contexts |

For saves with pre-indexed writeback, append `_x` to the integer or
floating-point save name and give the positive magnitude of the stack
adjustment. Use the same directive on the post-indexed restore.
The assembler checks operand ranges, alignment and instruction counts.
It relies on the programmer to match each directive to the instruction.

`.seh_endfunclet` can mark the end of the code before handler data.
`.seh_handler routine, @except` adds a handler RVA. Following LLVM,
`@unwind` alone leaves the ARM64 exception-handler bit clear.
`.seh_handlerdata` switches to the associated `.xdata` section so the
handler's data follows the record. See Microsoft's
[ARM64 exception handling ABI](https://learn.microsoft.com/cpp/build/arm64-exception-handling).

## CodeView

The `.cv_*` directives write records in the current section at the position of
each directive. A compiler normally selects `.section .debug$S,"dr"` and
supplies the stream signature `.long 4`, symbol headers and type records
in `.debug$T`. The assembler measures instruction offsets after relaxation.
Use `llvm-readobj --codeview file.obj` to inspect the result.

### Source files and lines

- `.cv_file` assigns a file number, with an optional checksum and kind.
  `.cv_filechecksums` emits the checksum table. `.cv_filechecksumoffset`
  writes one file's byte offset in that table.
- `.cv_string` adds a string and writes its offset. `.cv_stringtable`
  emits the shared string table, including file names.
- `.cv_func_id` introduces a function. `.cv_loc` records a row where the
  directive stands, so consecutive directives can share an address.
  `.cv_linetable id, start, end` emits the rows recorded so far as a
  `DEBUG_S_LINES` subsection. A `SECREL` and `SECTION` relocation pair
  refers to the start label.

### Inline call sites

Declare a distinct function ID for each call site. The parent after
`within` must already exist and may itself be an inline site. The file,
line and optional column after `inlined_at` give the caller's position.

```asm
        .cv_file 1 "main.c"
        .cv_file 2 "helper.h"
        .cv_func_id 0
        .cv_inline_site_id 1 within 0 inlined_at 1 8 3
f:
        .cv_loc 1 2 10 1
        nop
        .cv_loc 0 1 9 1
        ret
.Lend:
```

Here `.cv_linetable 0, f, .Lend` attributes the first instruction to
`main.c` line 8, column 3. Inside an `S_INLINESITE` record, write
`.cv_inline_linetable 1 2 10 f .Lend` for the corresponding instructions in
`helper.h`. These operands are the site ID, file and line of the inlinee's
definition, and start and end labels of the enclosing function. The
directive emits compressed binary annotations, including changes of file
and separate code ranges if execution returns to the inlinee.

### Variable locations

In a `.debug$S` symbols subsection, follow a local variable's `S_LOCAL`
record with one `.cv_def_range` per location. Each takes one or more
pairs of start and end labels, then the location kind and its operands.

```asm
        .cv_def_range .Lbegin .Lcall .Lresume .Lend, reg, 17
        .cv_def_range .Lcall .Lresume, frame_ptr_rel, -8
```

The first record places the variable in EAX, CodeView register 17, with a
gap from `.Lcall` to `.Lresume`. The second places it eight bytes below
the frame pointer during that gap. The assembler measures the ranges after
branch relaxation, splits spans longer than `0xf000` bytes, and requires
ordered, non-overlapping ranges in one section per directive.

| Location | Operands |
| --- | --- |
| `reg` | CodeView register number |
| `frame_ptr_rel` | Signed byte offset from the frame pointer |
| `subfield_reg` | Register number, byte offset in the parent variable |
| `reg_rel` | Base register number, flags, signed byte offset from the base |

The numbers are absolute expressions. Register numbers and flags fit 16 bits,
and offsets fit 32 bits.

### i386 frame data

For an i386 frame, place each prologue directive immediately after the
instruction it describes. The number after the function name is the
parameter size in bytes.

```asm
        .text
_f:
        .cv_fpo_proc _f 8
        pushl %ebp
        .cv_fpo_pushreg %ebp
        movl %esp, %ebp
        .cv_fpo_setframe %ebp
        subl $16, %esp
        .cv_fpo_stackalloc 16
        .cv_fpo_endprologue
        leave
        ret
        .cv_fpo_endproc
        .section .debug$S,"dr"
        .long 4
        .cv_fpo_data _f
        .cv_stringtable
```

Use `.cv_fpo_stackalign 16` after an instruction aligning ESP to 16 bytes.
Alignment requires a frame register and a positive power of two. Procedures
that omit a frame pointer can use `.cv_fpo_pushreg` and
`.cv_fpo_stackalloc` on their own. `.cv_fpo_data` emits a
`DEBUG_S_FRAMEDATA` subsection with the function's RVA, the span of each
unwind program and the byte counts for locals, parameters and saved
registers. The programs share the CodeView string table.
