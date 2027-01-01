# Mach-O objects

[Documentation](README.md) · [Project overview](../README.md)

`-f macho`, or a target triple for Darwin in `-a`, writes an `MH_OBJECT` for
x86-64, i386, ARMv7 or arm64. For example, assemble for macOS or iOS with

```console
$ rsasm -a arm64-apple-macos -o hello.o hello.s
$ rsasm -a thumbv7-apple-ios9.0 -o legacy.o legacy.s
```

The source is Darwin's assembly, as llvm-mc reads it for those triples:

- **Sections are segment and section pairs.** `.section __DATA,__data`, with
  an optional type, `+`-joined attributes and stub size
  (`.section __TEXT,__cstring,cstring_literals`), and the shorthands `.text`,
  `.data`, `.bss`, `.const`, `.const_data`, `.cstring`, `.literal4`,
  `.literal8`, `.literal16`, `.mod_init_func`, `.mod_term_func`,
  `.non_lazy_symbol_pointer`, `.lazy_symbol_pointer`, `.tdata`, `.tlv` and
  the rest of llvm-mc's list. `.zerofill` and `.lcomm` reserve zero-filled
  space. A `.comm` declaration stays undefined for `.ifdef`, and a later
  label or assignment can provide its definition. Repeating `.comm` updates
  the size and alignment. A `.comm` may not replace a label. All three
  directives take a power-of-two alignment exponent, as does `.align`.
  The four alignment bits in a common symbol allow exponents 0 through
  15. Zero-fill sections also support larger alignments, up to exponent
  31 in a 32-bit object or 63 in a 64-bit object, subject to address
  space. Use `.zero` or `.space` for zeros in a file-backed section.
  In x86 code, the default padding follows llvm-mc's active code mode.
  For example, `.p2align 4` can use a single 15-byte NOP in 64-bit mode.
  An explicit `.p2align 4, 0x90` fills with one-byte NOPs.
  There is no `.rodata`.
- **Symbols.** A label whose name starts with `L` is the assembler's own;
  every other name, `l_.str` included, reaches the symbol table, with no
  underscore added. An `L` name must be defined within the same file,
  even in a difference such as `Lend-Lend`. A `.L` prefix is linker-visible.
  `.globl`, `.private_extern`, `.weak_definition`,
  `.weak_reference`, `.alt_entry`, `.symbol_resolver` and `.no_dead_strip`
  declare symbols even without a reference. Clang's
  `.weak_def_can_be_hidden` sets both weak bits so the linker may hide
  the definition. `.reference` and `.lazy_reference` prevent dead stripping.
  The latter requests lazy binding while the symbol is undefined.
  `.subsections_via_symbols` lets the linker move individual atoms.
- **Raw symbol descriptors.** `.desc _name, expression` replaces the
  current `n_desc` bits. The expression must be an absolute 16-bit value
  from −32,768 to 65,535. A subsequent label definition clears the three
  low reference-type bits. Put `.desc` after the label to set those bits
  explicitly. A direct alias of a label inherits its descriptor.
- **Indirect symbols.** Each pointer or stub section owns a contiguous
  slice of the indirect symbol table. Its `reserved1` is the first index.
  Returning to a section appends entries to that section's slice, preserving
  the order of its pointers even when declarations are interleaved.
  Only `symbol_stubs` sections take a stub size. Write it explicitly as an
  unsigned 32-bit value, for example `.section __TEXT,__stub,symbol_stubs,none,16`.
  The size goes in `reserved2`.
- **Relocation modifiers** are Darwin's: `sym@GOTPCREL` on x86-64, and
  `sym@PAGE`, `sym@PAGEOFF`, `sym@GOTPAGE`, `sym@GOTPAGEOFF` and `sym@GOT` on
  arm64, where `:lo12:` is not accepted. A data field such as
  `.long _item@GOT - .` keeps its PC-relative slot relocation even when
  `_item` is defined in the same section.
- **arm64 linker optimization hints** use `.loh` followed by a name or
  number and a comma-separated list of instruction labels. The linker
  can use these addresses to shorten instruction sequences. See
  [Linker optimization hints](#linker-optimization-hints).
- **A thread-local variable** is reached through a descriptor the loader fills
  in for each thread, not through a place in a thread's block as in ELF:
  `sym@TLVP` in a RIP-relative operand on x86-64, and `sym@TLVPPAGE` with
  `sym@TLVPPAGEOFF` on arm64, neither of which takes an addend. The
  descriptor itself is three words the source writes in
  `__DATA,__thread_vars` (`.tlv`), and the initial value goes in
  `__DATA,__thread_data` (`.tdata`) or, where it is zero,
  `__DATA,__thread_bss`, which `.tbss symbol,size[,align]` reserves.
- **The [deployment target](#deployment-targets)** identifies the platform
  and minimum OS version. The triple also sets the
  [compact unwind](#compact-unwind) policy.
- `.build_version` writes `LC_BUILD_VERSION` and `.macosx_version_min`,
  `.ios_version_min`, `.tvos_version_min` and `.watchos_version_min` write the
  older `LC_VERSION_MIN_*` commands. The last such directive replaces the
  triple's version command. The unwind policy stays the same.
- **Data in code.** `.data_region` and `.end_data_region` mark a range
  in one section for `LC_DATA_IN_CODE`. Use `jt8`, `jt16` or `jt32` after
  `.data_region` for jump tables. Each range starts at a 32-bit object
  address and holds at most 65,535 bytes including alignment padding.
- **Linker directives.** `.linker_option "-lfoo"` writes an
  `LC_LINKER_OPTION` of arguments for the linker, and `.indirect_symbol` fills
  the indirect symbol table `LC_DYSYMTAB` points at -- one entry per pointer
  or stub, naming the symbol it stands for, or saying that the linker needs no
  symbol for a pointer this file defines itself. On arm64 `;` starts a
  comment.
- **Debugging information** goes in a `__DWARF` segment of its own and in
  `__TEXT,__eh_frame`, as llvm-mc writes it; see
  [Debug information](debug.md). Compiler-supplied location lists,
  string offsets and Apple accelerator tables such as `__apple_names`
  also receive `S_ATTR_DEBUG`. On arm64 a frame is described in
  `__LD,__compact_unwind` as well, and often only there, and on x86-64 from
  macOS 10.6 on; see [Compact unwind](#compact-unwind).

**A 32-bit object is narrower, and relocates differently.** i386 writes an
`mh_magic` header with no reserved word, an `LC_SEGMENT` of `section` records
rather than `section_64` ones, `nlist` entries rather than `nlist_64`, and
pads the file to four bytes rather than eight. Its relocations are Mach-O's
generic ones, which are the same on every 32-bit machine: one
`GENERIC_RELOC_VANILLA` for everything a field can hold, naming the target's
section wherever the field can be worked out here and the symbol only where
it cannot -- an undefined symbol, or a weak definition the linker may replace.
A PC-relative field keeps the whole distance from the end of the field, which
for a record naming a symbol is the distance as if the symbol were at zero,
since the linker adds its address to what it finds; x86-64's own relocations
are measured by the linker and carry the addend alone.

Two references need more than that, and get a **scattered** record, which
carries an address where the ordinary one carries a symbol index:

- A difference of two symbols. There is one relocation type and no addend
  field, so the only way to say `A - B` is to record both addresses, in a
  `GENERIC_RELOC_SECTDIFF` and the `GENERIC_RELOC_PAIR` written behind it
  holding B's. `LOCAL_SECTDIFF` is the same relocation where the symbol added
  is not a global one; the linker reads the two alike, and llvm-mc tells them
  apart as Darwin's own assembler did.
- A reference some way into a symbol whose section the record would otherwise
  name, since a section cannot say which of the symbols in it the field was
  measured from. The record holds the address it was measured from and the
  linker moves the field by however far that address moves. A reference with
  no offset needs none, and nor does one in a debugging section, where
  llvm-mc names the section whatever is in it.

`sym@TLVP` is i386's too, written in an absolute operand rather than a
RIP-relative one, since the machine has no PC-relative addressing, and in the
`sym@TLVP-L0$pb(%eax)` form position-independent code reaches a descriptor
through: one `GENERIC_RELOC_TLV` naming the descriptor, with the distance from
the PIC base left in the field.

A `.cfi_*` register is in Darwin's own i386 numbering, which swaps `%esp` and
`%ebp` against the psABI's (LLVM's `DWARFFlavour::X86_32_DarwinEH`);
`.debug_frame` takes them back, as llvm-mc does.

**Atoms and label differences.** A linker can move or drop the code from
one linker-visible label to the next. A reference across atoms uses a
relocation against the target atom, with the offset in that atom as an
addend. On arm64, a branch within a section resolves locally unless
`.subsections_via_symbols` permits the linker to move the atoms separately.

An assignment such as `.set Lptr, Lfield+4` keeps the atom of `Lfield`.
In a regular section, a reference to `Lptr` carries the offset of `Lfield`
in that atom plus four. An alias with a linker-visible name can itself be
the relocation target. In a literal section, even a private alias can
appear in the symbol table because the linker may merge individual items.

An exported alias can also refer to a definition in another object.

```asm
.globl _alias
.set _alias, _implementation
```

When `_implementation` is undefined or common, the object carries an
`N_INDR` entry for `_alias`. The linker reads the target name from the
string table. A chain of aliases points to its final target. The entry
has no space for an offset, so put any offset on the use instead, as in
`.quad _alias+4`. A symbol visible to the linker also cannot represent a
difference between sections. Write the difference at its use so the
assembler can emit the relocation pair there.

On 64-bit targets, `.long end-start` uses a `SUBTRACTOR` pair if the labels
belong to different atoms and the distance is still unknown when the
assembler reads the directive. To record an assembly-time distance instead,
use `Lsize = end-start` or `.set Lsize, end-start`, then `.long Lsize`.
Clang uses this form in DWARF to count bytes across aligned functions in
the same section. The size includes the final alignment padding.

Mach-O cannot represent every ELF relocation. For example, rsasm rejects
`adr` and conditional branches to another atom that require relocation,
32-bit absolute addresses on x86-64 and page references missing `@PAGE`.

## Linker optimization hints

On arm64, use a hint to tell the linker which instructions compute an
address together. If `_item` is close enough, the linker can turn this
pair into `adr` and `nop`.

```asm
Lpage: adrp x0, _item@PAGE
Ladd:  add  x0, x0, _item@PAGEOFF
       .loh AdrpAdd Lpage, Ladd
```

The names are case-sensitive. `.loh 7 Lpage, Ladd` is equivalent.

| Labels | Accepted kinds and numbers |
|---|---|
| 2 | `AdrpAdrp` (1), `AdrpLdr` (2), `AdrpAdd` (7), `AdrpLdrGot` (8) |
| 3 | `AdrpAddLdr` (3), `AdrpLdrGotLdr` (4), `AdrpAddStr` (5), `AdrpLdrGotStr` (6) |

Forward references are allowed. Every address must resolve in this
object. The `LC_LINKER_OPTIMIZATION_HINT` command points to records with
the kind, label count and addresses in source order, encoded as ULEB128.

## ARMv7 and Thumb

`-a armv7-apple-ios9.0` starts in ARM state. `-a thumbv7-apple-ios9.0`
starts in Thumb state. Both produce a 32-bit `CPU_SUBTYPE_ARM_V7` object.
Use `.arm` and `.thumb` to align the section and switch instruction sets.
`.code 32` and `.code 16` change state without adding padding. The named
form `.thumb_func _f` marks a symbol and leaves the current mode alone.

```asm
.syntax unified
.thumb
.globl _f
.thumb_func _f
_f:
    movw r0, :lower16:(_value-(Lpc+4))
    movt r0, :upper16:(_value-(Lpc+4))
Lpc:
    add r0, pc
    bx lr
.data
.p2align 2
_value:
    .long 42
```

The symbol table holds the even address of `_f` with `N_ARM_THUMB_DEF`.
A pointer to this global function or a global alias of it carries bit zero.
Use `.thumb_func` to mark a Thumb function. A raw `.desc` replaces the
symbol table flags without changing how the assembler encodes pointers.
Branch displacements exclude the state bit. For branches across instruction
sets, rsasm keeps an `ARM_RELOC_BR24` or `ARM_THUMB_RELOC_BR22` relocation
so the linker can handle the state change, even where llvm-mc folds a
same-section displacement. An explicitly narrow Thumb branch or a
conditional Thumb branch must resolve within the assembler. rsasm rejects
`b.n _external` even when another assembler silently widens it.

Each `movw` or `movt` relocation carries a following `PAIR`. That pair
preserves the other half of the 32-bit value, including carries and sign
bits. A difference such as the one above uses `ARM_RELOC_HALF_SECTDIFF`.
Both symbols must be defined in this object. The 24-bit section offset
limit on scattered relocations applies. Literal pools are recorded in
`LC_DATA_IN_CODE` and CFI produces `__TEXT,__eh_frame` with paired address
differences.

## Deployment targets

A Darwin triple can specify a deployment version, for example
`-a arm64-apple-ios17.2`. The environment suffix selects a simulator
or Mac Catalyst. Without a version, the assembler omits the deployment
load command unless the source sets one.

| Platform | Example triple | First release using `LC_BUILD_VERSION` |
|---|---|---|
| macOS | `x86_64-apple-macos10.14` | 10.14 |
| iOS | `arm64-apple-ios17` | 12 |
| tvOS | `arm64-apple-tvos16-simulator` | 12 |
| watchOS | `x86_64-apple-watchos9-simulator` | 5 |
| Mac Catalyst | `arm64-apple-ios16-macabi` | All |
| bridgeOS | `arm64-apple-bridgeos5` | All |
| DriverKit | `arm64-apple-driverkit21` | All |
| visionOS | `arm64-apple-xros2-simulator` or `arm64-apple-visionos2` | All |

Earlier releases use the corresponding `LC_VERSION_MIN_*` command.
A Darwin kernel number such as `darwin19` selects the macOS release
that shipped with it. Versions use 16 bits for the major component
and eight bits each for the minor and patch components.

For explicit arm64 deployment targets, the minimum versions follow
LLVM 22. They are macOS 11, iOS and tvOS simulators 14, Mac Catalyst
14, watchOS simulator 7, watchOS device 26 and DriverKit 20.
A lower request is raised to the minimum for that platform.

## Compact unwind

Darwin's linker does not read the frame table first. For each function it
reads one 32-bit word out of `__LD,__compact_unwind` and goes to
`__TEXT,__eh_frame` only where that word says the frame is a shape no word
can describe, so a frame described in one of the two alone is described
wrongly. On arm64, where llvm-mc writes the table for every triple, rsasm
writes it too: an entry per `.cfi_startproc` holding the function, its
length, the word, and the personality routine and language-specific data area
that frame's `.cfi_personality` and `.cfi_lsda` named. The entry is the
thirty-two bytes the linker reads, unless a `.cfi_lsda` encoding narrower
than a pointer leaves it short, which is what llvm-mc writes there too.

The word is `DarwinAArch64AsmBackend::generateCompactUnwindEncoding`'s, which
reads the directives in the order a compiler writes them:

- `UNWIND_ARM64_MODE_FRAME` for a frame pointer prologue: a `.cfi_def_cfa`
  naming `w29`, followed immediately by the `.cfi_offset`s that saved `w30`
  and `w29`, eight bytes apart. Each further pair of callee-saved registers
  (`x19`/`x20` up to `x27`/`x28`, then `d8`/`d9` up to `d14`/`d15`) sets a
  bit of its own, and has to be saved in register order and eight bytes below
  the pair before it.
- `UNWIND_ARM64_MODE_FRAMELESS` with the stack adjustment of the frame's one
  `.cfi_def_cfa_offset`, counted in sixteen-byte units and up to 65,520
  bytes. A frame with no directives at all is this with no adjustment, and
  that answer comes before the personality routine is looked at, so even a
  routine with no slot of its own leaves it alone.
- `UNWIND_ARM64_MODE_DWARF` for everything else — a second stack adjustment,
  a `.cfi_def_cfa_register`, registers saved out of order or alone, an
  escape, a state change, a personality routine other than
  `___gxx_personality_v0` or `___objc_personality_v0` — and that is the one
  word that also puts the frame in `__TEXT,__eh_frame`, which is written for
  those frames and no others.

On x86-64 and i386, macOS 10.6 introduced compact unwind support.
For example, `-a x86_64-apple-macos` omits the table and
`-a x86_64-apple-macos10.6` enables it. The iOS, tvOS, visionOS,
Mac Catalyst and simulator triples also enable it. On simulators,
a compact entry can describe the frame on its own. Other x86 targets
retain the frame in `__TEXT,__eh_frame` as well.

The word is `DarwinX86AsmBackend::generateCompactUnwindEncoding`'s, and where
arm64 gives each pair of saved registers a bit, x86-64 writes the registers
themselves — `%rbx`, `%r12` to `%r15` and `%rbp`, numbered 1 to 6:

- `UNWIND_X86_64_MODE_RBP_FRAME` for a frame pointer prologue, which is a
  `.cfi_def_cfa_register` naming `%rbp`. Everything before it set the frame
  pointer up and the mode says so by itself; everything after is the
  registers saved below it, three bits each in the order they were saved,
  five of which is all the word has room for and the sixth of which llvm-mc
  drops rather than give up. The lowest of them has to sit twenty-four bytes
  below the CFA, directly under the saved frame pointer, but they may be
  saved in any order and the ones after the first anywhere.
- `UNWIND_X86_64_MODE_STACK_IMMD` with the stack adjustment of the frame's
  last `.cfi_def_cfa_offset`, in eight-byte units and up to 2,040 bytes,
  followed by the number of registers saved and which permutation of the six
  they are — the number of an arrangement rather than the registers, which is
  what makes six of them fit in ten bits.
- `UNWIND_X86_64_MODE_STACK_IND` where the adjustment is larger than that:
  the linker reads it out of the `subq` that made the frame, and the word
  carries the offset of that instruction's immediate instead, counted past
  the pushes that saved the registers.
- `UNWIND_X86_64_MODE_DWARF` for everything else — a CFA register that is not
  `%rbp`, a seventh saved register or one the word cannot name, a register
  saved at the wrong distance below a frame pointer, a `.cfi_def_cfa`, an
  escape, a state change, a personality routine other than
  `___gxx_personality_v0` or `___objc_personality_v0`.

A frame with no directives at all gets no word and no entry, where arm64
gives it a frameless one; a table that would hold no entries is not written.

## Compatibility checks

`tools/macho-diff/run.sh` compares Mach-O objects against llvm-mc 22 on
x86-64, i386, ARMv7 (ARM and Thumb) and arm64. It runs single statements
from the shared instruction tests, Clang-style programs, line and frame
tables, compact unwind records and deployment triples. The summary counts
byte-identical objects separately from cases both assemblers refuse.

Known differences outside the comparison corpus include the following.

- Some x86-64 instructions follow GNU as. For example, `addl $sym, %eax`
  uses the short `05` form where llvm-mc writes `81 c0`.
- On x86-64 a private alias before the first visible label in its section
  can require a section relocation. rsasm preserves the address and any
  additional offset in a reference such as `.long Lalias+1`. llvm-mc 22
  writes the absolute address of `Lalias` and drops that offset.
- A negative addend on an arm64 branch or page reference is written as a
  24-bit two's-complement `ARM64_RELOC_ADDEND`. llvm-mc 22 writes the addend
  over the entry's type and length bits, which not even llvm-readobj can read
  back.
- A reference through the GOT on arm64 to a label some way into its atom is
  refused, since a GOT relocation has no addend; llvm-mc accepts it,
  relocating against the atom and writing the offset into the instruction.
- An ELF thread-local operator in a 32-bit object -- `foo@TPOFF`,
  `foo@GOTTPOFF` and the rest -- is refused, as it is in a 64-bit one.
  llvm-mc's 32-bit Mach-O writer looks at a modifier only to see whether it
  is `@TLVP` and otherwise drops it, writing the plain relocation and so
  assembling a different program from the one the source asked for; its
  64-bit writer refuses the same operators outright.
  `tools/macho-diff/i386-skip.txt` names the lines of the shared corpus this
  leaves out.
- `.cfi_personality` in an i386 object is refused. Darwin's CIE reaches the
  routine through the GOT, which an i386 object has no relocation for, and
  llvm-mc writes the distance to the routine itself -- as a difference of the
  routine and a label at the field, which it then refuses for any routine the
  object does not define, so a compiler's `___gxx_personality_v0` is refused
  either way. For a routine the object does define, llvm-mc writes a
  `SECTDIFF` naming that label; rsasm has no label inside the frame table to
  name and refuses the frame with the reason.

## Apple arm64 vector syntax

The arm64 assembler accepts the short vector notation Clang emits for
Darwin. The suffix on the instruction describes the first vector operand.
For example, `add.4s v0, v1, v2` is equivalent to
`add v0.4s, v1.4s, v2.4s`. In `sshll.2d v1, v1, #0` the source is
`v1.2s` because the instruction widens its input.

Lane transfers such as `mov.s v0[3], w1`, reductions such as
`umaxv.8h h0, v0` and register lists such as `ld1.s {v0}[2], [x8]`
use the same encoding checks as the forms with explicit register suffixes.
In `mov s0, v1[2]` the scalar destination supplies the lane size.
