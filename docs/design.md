# Design

[Documentation](README.md) · [Project overview](../README.md)

The interesting problems in an assembler are mostly about *when* things are
known, and the design is shaped around that.

**Lexing depends on the target and dialect.** `;` separates
statements in GAS and starts a comment in NASM; `1b` is a local-label reference
in GAS and the binary constant `1` in NASM. Within GAS, `#` is a comment on x86
but the immediate prefix on ARM, AArch64 and SPARC, where it is a comment only
in the first column — which is also what C preprocessor line markers look like.
So each backend supplies its comment syntax, and the lexer is configured from
it. A file is read one statement at a time, each after the one before it has
been assembled, which is what lets an `.arch` switch change how the next line
is spelled without a second pass or a guess.

**The parser stops at the statement level.** It finds labels, directives and
mnemonics; it does not look inside operands. `disp(base,index,scale)` and
`[base + index*scale + disp]` are x86's problem, and register lists are ARM's,
so the architecture backend gets the raw token tail and parses it itself.

**Expressions retain symbolic terms.** A relocatable value has the form
`plus - minus + addend`. That is what lets `end - start` be a constant while `end` alone is
not, and it is the same representation whether the answer comes out as bytes
or as a relocation.

**Positional references are bound where they are written.** `.` and `1f` mean
different things depending on where in the file they appear, which is
information that no longer exists by the time an expression is evaluated. Both
are rewritten into ordinary symbol references as soon as the statement
containing them is parsed.

**Macro expansion is textual, and re-lexed.** Substituting tokens cannot
express what macro bodies rely on: `.L\@_loop:` has to paste the invocation
counter into the middle of an identifier, and there is no token meaning "join
these". Expanding into text and re-lexing gives that for free, and it is what
GNU as does, so bodies written for it behave the same way. The expansion
becomes a real entry in the source map, which turns out to be a feature — a
diagnostic inside a macro points at the expanded line and names the macro it
came from.

**Relocations describe the computation.** A backend picks the ELF
relocation number for each field it leaves to the linker, and also says what
the field computes — a branch, a load through the GOT, the page of an address
(`RelocClass`) — which the ELF writer has no need of. Mach-O numbers the same
meanings differently and splits some of them further, so its writer maps the
description instead of second-guessing ELF's numbers.

**A fragment that might change size carries every candidate.** An instruction
whose branch could be short or long is encoded *both* ways at parse time; the
layout pass picks an index into that list. Most backends only increase
the index. Some targets, including RX and ARM, allow shrinking too.
A pass limit catches layouts that keep changing. The parser runs only once.

**Repeated data can stay compact through layout.** For a long `.fill` or a
fixed NASM `times` with no symbolic fields, the fragment stores the pattern
and its total byte count. A deferred `times` count can change as branches
grow. After layout, the output writer copies the pattern directly into the
image. Constant `.space` fills, `.org` gaps and explicit alignment bytes
use the same approach. Symbolic fills still need a relocation at each
position, and executable alignment can require target-specific no-ops.

## Adding an architecture

Implement `arch::Architecture` and register it in `arch::lookup`. The trait is
the whole seam. It is sealed so that it can keep growing, so a backend lives in
this crate and also implements the empty `arch::sealed::Sealed`. Mark a method you add to the
trait `#[doc(hidden)]`, unless callers of the library need it:

```rust
fn assemble(&self, cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>) -> Option<Vec<Variant>>;
```

The backend receives a mnemonic and the tokens after it, and returns the
candidate encodings with their fixups. It never touches sections, symbols or
addresses — those belong to the core, which is why two backends can write into
the same file. `.arch` switches between them at any point.

Fixed-width encodings rarely have a contiguous displacement field, so a fixup
can carry a function that scatters the value through the instruction word,
together with the field's real width and alignment. That is what lets a 26-bit
AArch64 branch offset be range-checked as 26 bits rather than as the 4 bytes
it lives in.

A few conventions really are per target and have trait methods with defaults:
`comments` (which characters start one), `word_bytes` (how wide `.word` is —
2 on x86 and PowerPC, 4 on the other RISC targets), `section_align` (the
alignment a section starts with) and `defers_to_linker` (which references to
a symbol in their own section are still relocated).

Add tests that check the instruction fields and relocations against the
architecture manual and ABI. Include boundary values, rejected inputs
and linked examples where the final address affects the result. Add a
comparison corpus under `tools/` for a toolchain that supports the target.
See [verification](verification.md) for the workflow.
