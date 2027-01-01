# ELF objects

[Documentation](README.md) · [Project overview](../README.md)

Run `rsasm -a x86-64 -o hello.o examples/hello.s` from the repository root
to write a relocatable ELF object. Inspect the section headers, symbol
table and relocations with `readelf -WSsr hello.o`. The architecture
selected at startup determines the ELF class and machine number. Later
mode changes such as `.code32` affect instruction encoding.

## Deriving a section name

With `--sectname-subst`, GNU `.section` and `.pushsection` expand each
`%S` in an unquoted name to the name of the current section. For example,
this macro puts a byte in `.text.tags` or `.init.tags` depending on where
you invoke it, then resumes assembly in the original section.

```asm
.macro tag value
    .pushsection %S.tags,"a",@progbits
    .byte \value
    .popsection
.endm
.text
tag 1
.section .init,"ax",@progbits
tag 2
```

Quoted names such as `"%S.tags"` stay literal. Expansion runs once,
even if the original section name contains `%S`. An expanded name can
occupy up to 1 MiB.

## Choosing which symbols to keep

`--keep-locals` includes named `.L` labels even when no relocation
needs them. The shorthand `-L` works when assembling. With `--link`,
`-L dir` still adds a library search directory, so use the long form.
`--strip-local-absolute` removes local absolute constants unless the
object needs an entry for them. Global definitions remain visible.

Use `--reloc-section-sym=internal` to preserve local names in relocations
while still converting numeric, anonymous and `.L` labels to section
references. The default `all` converts all eligible local labels. With
`none`, even temporary labels can appear in the symbol table when a
relocation needs them. Each conversion moves the label's offset into
the relocation addend. Relocations that require a particular symbol
kind, including TLS references, keep their ABI rules.

`--elf-stt-common=yes` uses `STT_COMMON` for ordinary common blocks.
The default `--elf-stt-common=no` uses `STT_OBJECT`. Both modes keep
`SHN_COMMON` and preserve the TLS type of thread-local common blocks.

## GNU function and object symbols

An ELF `.size` expression must be constant after layout. Forward
differences such as `.size fn,end-fn` work when the two labels are in
the same section. With `--size-check=warning`, a nonconstant size
produces a warning and a zero size. The default is `--size-check=error`.
The warning follows `--no-warn` and `--fatal-warnings`.

Use `.type pick,@gnu_indirect_function` or `.type pick STT_GNU_IFUNC`
for a function selected at load time. Assign the function name to a
resolver that returns the selected implementation's address. GCC and
Clang use this pattern for `ifunc` and `target_clones` on x86-64.

```asm
.type resolver,@function
resolver:
    lea implementation(%rip), %rax
    ret
.size resolver, .-resolver
.globl pick
.type pick,@gnu_indirect_function
.set pick,resolver
implementation:
    mov $41,%eax
    ret
```

`pick = resolver` works too. Both forms copy the resolver's size. Even a
local indirect function needs a relocation for a call in its own section.
The linker uses the symbol to arrange the call through the resolved entry.
MIPS does not support this symbol type.

G++ uses `.type shared,@gnu_unique_object` for inline variables. The ELF
symbol table records an object with `STB_GNU_UNIQUE` binding so the GNU
dynamic linker can share one definition across loaded libraries. Both
GNU extensions select the GNU OS ABI in the ELF header.

## Common symbols

`.comm buffer,64,16` reserves a tentative 64-byte definition aligned to
16 bytes. The linker assigns its address. `.common` is a synonym.
`.type buffer,@common` or `.type buffer STT_COMMON` starts with a size
of zero. A later `.comm` can supply a size, or a label can define the
object. Repeating `.comm` keeps the first nonzero size. A common symbol
cannot be weak.

For local storage in `.bss` use `.lcomm buffer,64` or write `.local buffer`
before `.comm buffer,64,16`. With GNU syntax both forms allocate in `.bss`
subsection 1, after ordinary `.bss` declarations even if they come later
in the source. The Sun syntax with a quoted segment name
such as `.comm buffer,64,"bss"` always requests a global common block.
Use `.tls_common buffer,64,16` for thread-local storage.

For the x86-64 large code model, `.largecomm buffer,1073741824,32`
declares a 1 GiB block with 32-byte alignment. A global common uses
`SHN_X86_64_LCOMMON`. A preceding `.local buffer` reserves space in
`.lbss` with `SHF_X86_64_LARGE` and adds no data bytes to the file.
This works with both the LP64 and x32 ABIs. In 16-bit or 32-bit code
rsasm warns and falls back to `.comm`. For a final `--link` with the
bundled qld, large tentative definitions use ordinary common placement.
They retain the requested size and alignment. Use GNU ld for a link
that requires separate placement of global large commons.

## Source and compiler metadata

An unnumbered `.file "src/main.c"` emits a local `STT_FILE` symbol.
Repeated file names are allowed. The numbered form belongs to the
[DWARF line table](debug.md).

`.ident "compiler name"` appends a NUL-terminated string to the mergeable
`.comment` section. `.version "1.2"` adds an `NT_VERSION` record to
`.note`. Both leave the current section and `.previous` unchanged.
For a public API version use `.symver` instead.

## Weak references

`.weakref optional_hook, hook` makes `optional_hook` an assembly-only
alias. A reference to `optional_hook` names `hook` in the relocation.
If all references go through weak aliases and `hook` is undefined, the
linker may leave it unresolved. A direct reference, definition or
explicit binding of `hook` keeps its ordinary effect, even when written
before `.weakref`. Use `.weak hook` for an explicitly weak symbol.

## Symbol versions

Use `.symver` to export several implementations under the same public
name. The linker also needs a version script defining the version nodes.

```asm
.globl old_api, current_api
.symver old_api, api@LIB_1.0, remove
.symver current_api, api@@LIB_2.0, remove
old_api:
    mov $1, %eax
    ret
current_api:
    mov $2, %eax
    ret
```

The double `@@` selects the default version for new callers. To request
the older version, a consumer can declare `.symver imported, api@LIB_1.0`
and use `call imported@PLT`. An undefined symbol cannot declare a default
version. The `@@@` form renames a definition to the default version and
an undefined reference to the single-`@` version.

The optional third operand controls the original definition. `remove`
redirects references to the versioned symbol, while `local` and `hidden`
change the original binding or visibility. Omitting it keeps the original
and the versioned alias. A definition can have multiple aliases, but a
relocation to a removed name needs exactly one version to target.

## x32 ABI

Select `--x32`, `-a x32` or `-a x86_64-linux-gnux32` for x86-64
instructions with 32-bit pointers. NASM source can use `-d nasm -f elfx32`.
The object uses ELF32, machine `EM_X86_64`, and 12-byte RELA entries with
AMD64 relocation numbers. `.dc.a` and DWARF addresses occupy four bytes.
The stack still holds eight-byte return addresses.

```sh
gcc -mx32 -O2 -S module.c -o module.s
rsasm --x32 -o module.o module.s
readelf -hWr module.o
ld -m elf32_x86_64 -r module.o -o combined.o
```

Use an x32-capable linker such as GNU ld with the `elf32_x86_64`
emulation, or `gcc -mx32` with an x32 runtime. The built-in `--link`
option supports only 64-bit images. Executing an x32 program also requires
operating system support for the ABI.

`.quad symbol` and `.quad symbol@SIZE` allow 64-bit data with signed
32-bit relocation addends. Large-model GOT, PC-relative and thread-local
64-bit relocations require ELF64.

## ELF32 for 16-bit code

Use `-f elf32` with any of the following targets. The object stores
32-bit section offsets and symbol values. Instructions still use their
native address widths.

| Target | ELF machine | Relocations |
|---|---|---|
| `i8086`, `8086` and other x86 profiles in 16-bit mode | `EM_386` | i386 REL, including `R_386_16` and `R_386_PC16` |
| `z80`, `z180`, `gbz80` | `EM_Z80` | RELA with ISA flags 1, 2 or 5 |
| `68hc11`, `68hc12` | `EM_68HC11`, `EM_68HC12` | Big-endian REL with the 16-bit int and 64-bit double ABI |

Z80 supports external addresses, relative branches, signed index
displacements, `<`, `>` and `^` byte selection, and `.loword()` and
`.hiword()`. Game Boy high-page operands must resolve during assembly.
The Intel 8080, 8085 and Rabbit targets use [VOBJ](vobj.md) for separate
modules because they have no Z80 ELF subtype.

68HC11 and 68HC12 support whole-field 8-, 16- and 32-bit addresses
and 8- or 16-bit PC-relative fields. Choose a branch whose destination
will be within range after linking. The writer does not request linker
relaxation or emit paged-address and split indexed relocations.

For example, when a short `bra ext` follows a three-byte `jsr ext`,
the displacement byte is at offset 4 and the next PC is at 5. The
`R_M68HC11_PCREL_8` field holds an addend of -1. Linking `ext` at offset
10 gives a displacement of 5. GNU as 2.47 with `-S` writes -5 in this case,
making GNU ld subtract the field offset twice.

## Sections and groups

ELF32 and ELF64 use extended numbering automatically once the object
reaches 65,280 section headers. `readelf -h` then shows a zero count
followed by the actual count in parentheses. Symbols in high-numbered
sections use a companion `.symtab_shndx` table. Existing absolute and
common symbols keep their special indices.

Explicit declarations survive even if a section is empty. For example,
`.section .note.GNU-stack,"",@progbits` tells a GNU linker that the file
does not require an executable stack. `--noexecstack` adds this marker
and `--execstack` sets its executable flag. The last option wins. An
explicit executable stack requirement in the source is preserved in
either case.

A section reopened by name retains its original entry size. Pointer
arrays use the target pointer width as the entry size for `@init_array`,
`@fini_array` and `@preinit_array`.

Use the GNU [section flags](https://sourceware.org/binutils/docs/as/Section.html)
to control which input sections the linker keeps. For instance, GCC uses
`R` for data declared with the `retain` attribute.

```asm
.section .registrations,"aR",@progbits
.quad plugin_init
```

With `--gc-sections`, a linker supporting `SHF_GNU_RETAIN` keeps this
registration even when no other section references it. The `e` flag
excludes a section from the final executable or shared library. A numeric
flag mask may be combined with flag letters. Unknown letters are errors.
Use `E` for an explicit entry size without merging, or `S` for strings
with a default character size of one byte.

`o` associates metadata with a code section. The target may be a forward
label. The assembler fills in the section index when writing the object. For example,
GCC emits this pattern with `-fpatchable-function-entry`.

```asm
.pushsection __patchable_function_entries,"awo",@progbits,.Lentry
.quad .Lentry
.popsection
.Lentry:
    nop
    ret
```

Append `,unique,1` to a section declaration to give it a distinct identity.
Repeat that ID to reopen it. IDs range from 0 through 4294967295. These
numbers distinguish sections during assembly and do not change their names.

On x86-64, large sections such as `.ldata`, `.lrodata` and `.lbss` use
`SHF_X86_64_LARGE` per AMD64 psABI table 4.4. Use the `l` flag to mark a
custom section. Uninitialized `.lbss` storage occupies no file space.

For mergeable strings and constants (`SHF_MERGE`), the linker can
rearrange individual entries. PC-relative references and references
with a nonzero addend keep their local target labels so the linker can
identify the entry before applying the displacement.

A compiler can put each copy of an inline function in a COMDAT group.
This x86-64 example names the group and its signature symbol `twice`.

```asm
.section .text.twice,"axG",@progbits,twice,comdat
.weak twice
.type twice,@function
twice:
    leal (%rdi,%rdi), %eax
    ret
.size twice, .-twice
```

Use `readelf --section-groups` to check the group members. The group
header refers to the symbol table and its signature. A linker can
discard duplicate groups as units, including their relocation sections.
Use `?` to put a new section into the current section's group. Use
`.attach_to_group name` to add an existing section. A leading `+` or `-`
in the flag string copies the current section's flags and adds or removes
the specified attributes. The type is inherited unless explicitly given.

`.addrsig` requests an LLVM address-significance table. Use
`.addrsig_sym symbol` to mark an address that must stay distinguishable
when the linker folds identical code. The table holds ULEB128 indices
into the final symbol table.

## Relocation checks

A relocation defines how a linker computes a value, the bits it may
rewrite and which results it can represent. For example, an APX
`addq $symbol,%rbx,%rax` sign-extends its 32-bit immediate. The ELF
relocation `R_X86_64_32S` lets the linker diagnose a positive value of
`0x80000000` that would change sign.

For `movq sym@GOTPCREL(%rip),%r17`, `R_X86_64_CODE_4_GOTPCRELX`
identifies the four bytes preceding the displacement. The linker can
then preserve the REX2 register extension bits when it relaxes the
instruction. See [linking](linking.md#apx-references) for qld support.

### Explicit relocations

Use [`.reloc offset,type[,expression]`](https://sourceware.org/binutils/docs/as/Reloc.html)
to attach a relocation without changing the section bytes. A numeric
offset counts bytes from the start of the current section. A label plus
an offset selects the label's section. Positions resolve after branch
relaxation. An omitted expression uses symbol zero with addend zero.

For example, this x86-64 call has a four-byte displacement. The linker
measures the PC-relative relocation from the start of the displacement,
so the addend accounts for the four bytes to the next instruction.

```asm
.byte 0xe8
.reloc ., R_X86_64_PC32, answer-4
.long 0
```

rsasm recognizes x86-64 and i386 relocation names, common AArch64,
MIPS, PowerPC and RISC-V static relocations, and the target's available `BFD_RELOC_8`,
`BFD_RELOC_16`, `BFD_RELOC_32`, `BFD_RELOC_64` and `BFD_RELOC_NONE`
aliases. The field must fit in the section. On ELF REL targets such as
i386, place the addend directly in the field and give `.reloc` just the
symbol. A separate nonzero addend would be lost and is diagnosed.

## Arm exception handling

The ARM and Thumb ELF backends use `.fnstart` and `.fnend` to delimit
a function's unwind annotations. This example records the saved registers
and eight bytes of stack space.

```asm
.syntax unified
.text
.type f,%function
f:
    .fnstart
    .save {r4, lr}
    push {r4, lr}
    .pad #8
    sub sp, sp, #8
    bl work
    add sp, sp, #8
    pop {r4, pc}
    .fnend
.size f, .-f
```

The annotations describe the stack changes made by the instructions.
The assembler does not infer a prologue from the code.

- Use `.vsave {d8-d11}` for VFP saves such as `vpush`. A contiguous
  range can cross d15/d16, in which case there are two unwind opcodes.
  Q-register names also work. The older `.save {d8-d11}` describes
  FSTMFDX, which saves an extra word and supports d0 through d15.
- Use `.setfp fp,sp,#offset` to record a frame pointer set relative to
  SP. For an intermediate copy of SP, use `.movsp r7,#offset` before
  `.setfp fp,r7`. The base for `.setfp` is SP or the register named by
  the last `.movsp` or `.setfp`. Each offset defaults to zero and must
  be a multiple of four.
- For return-address authentication, place `ra_auth_code` in the saved
  register list at its position on the stack, as in
  `.save {r4-r7,ra_auth_code,lr}`. Use `.pacspval` to record the SP value
  for authentication.
- Use `.unwind_raw 8,0xb1,3` for a group of literal unwind bytes. Here
  the stack depth increases by eight bytes and `0xb1,3` restores r0
  and r1. Groups unwind in reverse prologue order, keeping the byte
  order within each group. The assembler checks the byte range and
  table capacity. The author is responsible for the opcode semantics.
- Use `.cantunwind` before `.fnend` when the unwinder must stop at that
  function.

Check the result with `readelf -SWru file.o`. Each `.ARM.exidx*`
section has type `SHT_ARM_EXIDX`, carries `SHF_LINK_ORDER` and links
to its code section. Each entry contains a place-relative reference
to the function and one more word. That word holds the value 1 for
`.cantunwind`, a compact program of up to three bytes, or an
`R_ARM_PREL31` reference into `.ARM.extab*`. Both tables follow the code
section's COMDAT group. For `.gnu.linkonce.t.key` the matching names are
`.gnu.linkonce.armexidx.key` and `.gnu.linkonce.armextab.key`.

### Personalities and exception descriptors

By default rsasm selects the first compact personality that fits. Use
`.personalityindex` to choose a specific format.

| Index | Unwind byte capacity | Descriptor format |
| --- | --- | --- |
| 0 | 3 | Short, 16-bit scope fields |
| 1 | 2 plus up to 255 extra words | Short, 16-bit scope fields |
| 2 | 2 plus up to 255 extra words | Long, 32-bit scope fields |

Compact entries have an `R_ARM_NONE` dependency on the corresponding
`__aeabi_unwind_cpp_prN`. Without explicit descriptors, index 0 fits in
the index entry itself and indices 1 and 2 get an empty descriptor list
in the handling table.

For a custom personality, use `.personality routine`. Its handling table
entry starts with a PREL31 reference to the routine, followed by an extra
word count, three unwind bytes and up to 255 more instruction words.
As in LLVM, the assembler adds no descriptor terminator to this format.

`.handlerdata` ends the unwind annotations and switches to the handling
table immediately after the instruction words. Supply the full descriptor
sequence expected by the personality, including any required terminator.
Labels, alignment, `.uleb128` and relocations such as `.long typeinfo(target2)`
and LLVM's `.word landing_pad(prel31)` work here. The next table entry
starts at a word boundary. `.fnend` restores the code section.

```asm
.text
g:
    .fnstart
    .save {r4, lr}
    push {r4, lr}
    bl work
    pop {r4, pc}
    .personality my_personality
    .handlerdata
    .word 7                 @ descriptor defined by my_personality
    .fnend
.size g, .-g
```

Use only one of `.cantunwind`, `.personality` and `.personalityindex` per
function. A function marked `.cantunwind` cannot have handler data.
See [EHABI32](https://github.com/ARM-software/abi-aa/blob/main/ehabi32/ehabi32.rst)
for opcode meanings and descriptor layouts.

## AArch64 build attributes

The AArch64 backend writes the ELF `.ARM.attributes` format defined by
[Arm BuildAttr64](https://github.com/ARM-software/abi-aa/blob/main/buildattr64/buildattr64.rst).
For example, Clang uses the following directives to describe Branch Target
Identification and pointer authentication.

```asm
.aeabi_subsection aeabi_feature_and_bits, optional, uleb128
.aeabi_attribute Tag_Feature_BTI, 1
.aeabi_attribute Tag_Feature_PAC, 1
```

The feature tags BTI, PAC and GCS have numbers 0, 1 and 2 and take
values 0 or 1. The `aeabi_pauthabi` subsection uses `required, uleb128`.
Its tags `Tag_PAuth_Platform` and `Tag_PAuth_Schema` have numbers 1 and 2.
These declarations describe the object. They do not insert instructions
or generate `.note.gnu.property`.

Private subsections can also use `ntbs` for NUL-terminated byte strings.
To return to a previously declared subsection, use `.aeabi_subsection name`.
A repeated declaration must keep the same header, and repeated assignments
to a tag must agree. Use `readelf -A file.o` to inspect the result.

## PowerPC64 function entry points

Use `.abiversion 2` for the [OpenPOWER ELFv2 ABI](https://github.com/OpenPOWERFoundation/ELFv2-ABI).
The example below initializes register 2 from the global entry address
in register 12. A local call within the same table of contents (TOC) can
skip both instructions. The linker selects the entry point, including for
a local branch in the same section.

```asm
.abiversion 2
.globl compute
.type compute,@function
compute:
    addis 2,12,(.TOC.-compute)@ha
    addi 2,2,(.TOC.-compute)@l
.localentry compute, .-compute
    li 3,42
    blr
```

The assembler evaluates the offset after layout and encodes it in
`st_other`. The second entry can be 4, 8, 16, 32 or 64 bytes past the
first. Values 0 and 1 describe a single entry, with register 2 preserved
or caller-saved respectively. Code 7 is reserved in the ELFv2 symbol
table. A `.localentry` implies ABI version 2. An explicit version 1
conflicts with it. Use `.quad compute@localentry` to request the address
of the local entry.

In a TOC section, `.tc item[TC],item` aligns to a pointer boundary and
emits a pointer to `item`. The storage class in brackets comes from XCOFF.
For ELF, define a label separately to refer to the slot. On 32-bit
PowerPC a TOC entry occupies four bytes.

### ELFv1 descriptors

The [PowerPC64 ELFv1 ABI](https://refspecs.linuxfoundation.org/ELF/ppc64/PPC-elf64abi.html)
defines three doublewords for a function descriptor in §3.2.5. The first
selects the code entry. The second asks the linker for the TOC base using
`R_PPC64_TOC` against symbol zero. The last holds the environment pointer,
usually zero.

```asm
.abiversion 1
.section .opd,"aw",@progbits
.p2align 3
.globl example
.type example,@function
example: .quad .Lcode, .TOC.@tocbase, 0
.text
.Lcode: blr
```

`.TOC.@tocbase` accepts a constant addend and requires an eight-byte field
in a relocatable PowerPC64 ELF object. The expression introduces no
undefined `.TOC.` symbol.

### POWER10 PC-relative optimization

The [ELFv2 ABI](https://openpowerfoundation.org/specifications/64bitelfabi/)
lets the programmer indicate that a GOT load and a later memory access
can be combined. The programmer must ensure that the register lifetimes
permit the change. Use a label after the prefixed load so any automatic
padding before the instruction stays out of the offset.

```asm
pld 9, item@got@pcrel(0), 1
.Lafter:
.reloc .Lafter-8, R_PPC64_PCREL_OPT, .-(.Lafter-8)
lwz 3, 0(9)
```

rsasm places the hint immediately after the address relocation at that
offset. The addend gives the byte distance to the second instruction.
The assembler checks the distance, section bounds, and presence of a
matching relocation. The linker decides whether to combine the accesses.
