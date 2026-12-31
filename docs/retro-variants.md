# 6502 and Z80 family targets

Build with the `retro` feature and choose the processor with `-a`. These
targets default to the [8-bit dialect](dialects.md#the-8-bit-dialect).
Use [flat images](usage.md#flat-images) or [VOBJ](vobj.md) for separate modules.
Several 6502 variants support [o65](o65.md).
`z80`, `gbz80` and `z180` also support [ELF32](elf.md#elf32-for-16-bit-code).

```sh
rsasm -a 65c02 -f bin -o rom.bin program.s
rsasm -a gbz80 -f bin --hex cartridge.s
```

The CPU choice affects both encoding and which source words are instruction
names. Indent instructions and put a colon after each label. A bare word in
the first column can define a label on one CPU and be an instruction on another.

## 6502 family

| Target | Other accepted names | Instruction set |
|---|---|---|
| `6502` | `mos6502`, `m6502` | The 151 documented NMOS opcodes |
| `6502dtv` | `dtv`, `dtv02`, `65dtv02` | C64 DTV `BRA`, `SAC #n` and `SIR #n` and the [DTV subset of undocumented 6510 operations](https://cc65.github.io/doc/cpus.html#ss2.3) |
| `65sc02` | | Basic CMOS additions such as `PHX`, `BRA` and `STZ` |
| `r65c02` | | Rockwell CMOS set including `BBR`, `BBS`, `RMB` and `SMB` |
| `65c02` | `w65c02`, `wdc02` | WDC CMOS set with Rockwell bit operations, `STP` and `WAI` |
| `65ce02` | `csg65ce02` | Commodore Z register, stack-relative modes, word operations and long branches |
| `4510` | `csg4510` | CSG 4510 with `MAP` in the 65CE02’s `AUG` slot and `EOM` |
| `45gs02` | `mega65` | MEGA65 `MAP`, `EOM`, Q operations and 32-bit indirect addressing |
| `huc6280` | `hu6280`, `6280` | Hudson Soft memory mapping, block transfers, VDC stores and mask tests |
| `65802`, `65816` | `65c802`, `65c816`, `w65c802`, `w65c816` | WDC register-width modes, banked addressing, stack-relative addressing and block moves |

Use `#$12` for an immediate and `$12` for an address. A known address in the
direct page gets the short encoding when one exists. Forward labels default
to absolute when the instruction has an absolute form. Force the width with
`z:` for a direct-page operand, `a:` for a 16-bit address and `f:` for a 24-bit
address. The byte selectors `<`, `>` and `^` extract the low, high and bank
bytes respectively. Prefixes follow the ca65 convention.

In the 8-bit dialect, a cheap local name such as `@loop` belongs to the
preceding non-local symbol. A new non-local label or assignment allows
the same cheap name to be used again. An unnamed `:` label is independent
of those scopes. Refer to the next or previous unnamed label with `:+`
or `:-`, and repeat the sign to go farther, as in `:--`.

```asm
start:  ldx #3
@loop:  dex
        bne @loop
        beq :+
        nop
:       rts
```

Use `.zeropage`, `.segment "ZEROPAGE"` or `.segment "VARS": zeropage` to
declare zero-page variables. The custom segment qualifier also accepts
`zp` and `direct`. References to these labels use short addressing even
when their final numeric addresses are unknown. Use `.globalzp`,
`.importzp` or `.exportzp` before the first reference to promise that a
forward symbol is in the zero page. These declarations control instruction
selection. They do not place the segment at a particular address, and
the assembler checks the final address when writing a flat image.

```asm
        .zeropage
ptr:    .res 2
        .code
        lda ptr
        sta ptr+1
```

The Rockwell bit number can be part of the mnemonic or a separate constant.

```asm
        smb3 $21
again:  bbr 3,$21,again
        rmb3 $21
```

The HuC6280 direct page is `$2000` through `$20ff`. For example, `lda $12`
uses absolute addressing and `lda $2012` uses direct-page offset `$12`.
`lda z:$12` requests that offset explicitly. Use `tst #mask,address,x`
for a masked indexed test. The block transfers `TII`, `TDD`, `TIN`, `TIA` and
`TAI` each take three 16-bit expressions in source, destination, length order.

### ca65 procedures and scopes

A `.proc` defines a label at its entry point and opens a scope until
`.endproc`. Use `.scope name` and `.endscope` to group names without creating
an entry label. Omitting the name makes a scope private. Procedures and
scopes can nest, and each can reuse labels from other scopes.

```asm
        jsr wait
.proc wait
loop:   lda $2000
        bne loop
        rts
.endproc
        .word wait::loop
        .byte .sizeof(wait)
```

A plain reference looks first in its own scope, including definitions later in
the source, then in enclosing scopes. A visible outer symbol can determine
the address width before a local definition supplies the final value. Use
`a:` to request absolute addressing when the local address may exceed 255.

Use `outer::inner::name` to name a member and `::name` to start at the global
scope. The named scopes must already exist. The final symbol can be defined
later.

For an ordinary label, `.sizeof(name)` counts the bytes emitted on the same
statement, including any alignment padding. A label on its own line has size
zero. Use `.align 4,0` to fill with zeros. Code sections default to the
processor’s NOP opcode.

For a procedure or named scope, `.sizeof(name)` counts the bytes emitted
in the segment active when the scope opened, including any emitted after
switching back to it. If that segment stayed empty, ca65 uses the first
segment with bytes in the scope. It checks `CODE`, `RODATA`, `BSS`, `DATA`,
`ZEROPAGE`, `NULL` and then user segments in creation order. An empty
procedure or named scope has no size.

**Forward sizes are an rsasm extension.** ca65 2.19 requires a known
size at the point of use. In instruction operands, assignments and data
directives, rsasm can resolve the size of a later label, scope, procedure,
record or member. A visible definition still takes precedence. A size
needed while reading the source, such as an `.if` condition, a `.repeat`
count or a structure field count, must already be known.

```asm
        lda #.sizeof(message)    ; loads 3
        .res .sizeof(Header)     ; reserves two bytes
message: .byte "OK", 0
.struct Header
        length .word
.endstruct
```

### ca65 structures and unions

Use `.struct` and `.union` to define field offsets without emitting bytes.
A structure lays out its fields consecutively. Union fields share a starting
offset and the largest field determines the union size.

```asm
.struct Point
        left    .word
        top     .word
.endstruct

.struct Line
        ink     .byte
        points  .tag Point 2
.endstruct

lines:  .tag Line, 2
        lda lines + Line::points + Point::top
        .byte .sizeof(Line), .sizeof(lines)
```

Here `Line::points` is 1 and `Point::top` is 2. Each line occupies nine
bytes, so `.tag Line, 2` reserves 18 bytes. Inside a declaration the count
follows the type without a comma. Embedding a type with `.tag` allocates
its size. Use the embedded type’s own name to look up its fields.

| Allocator | Bytes per element |
|---|---|
| `.byte`, `.res` | 1 |
| `.word`, `.addr`, `.dbyt`, `.dbyte` | 2 |
| `.faraddr` | 3 |
| `.dword` | 4 |
| `.tag Type` | `.sizeof(Type)` |

Only `.res` requires a count. Use a positive constant for the count.
ca65 2.19 spells the double-byte allocator `.dbyt`. The spelling `.dbyte`
in its manual also works inside declarations.

Named nested declarations start at offset 0 in a new scope. Anonymous
declarations share the enclosing scope and inherit its current offset.
Inside a declaration, `.org` changes the next field’s offset without
adding padding. For example, this register block has a size of three
bytes and `Port::data` equals `$2001`.

```asm
.struct Port
        .org $2000
        status .byte
        data   .word
.endstruct
```

### Commodore and MEGA65

On the 65CE02, 4510 and 45GS02, use `lda ($20),z` for Z-indexed indirection
and `sta (4,sp),y` for a stack-relative store. A branch that exceeds the
signed byte range grows to the native three-byte form. Use `lbne label`
or `bne.w label` to force a wide branch. The processor measures both
displacements from the opcode address plus two.

On the 45GS02, `lda [$20],z` accesses a byte through a 32-bit pointer.
Q combines A, X, Y and Z. The Q operations use the two-byte `$42 $42`
prefix, followed by `$ea` when a 32-bit pointer is involved. For `LDQ`
both `($20),z` and `[$20],z` spellings are also accepted.

```asm
        ldq ($20)       ; Q through a 16-bit pointer
        adcq $1234
        aslq q
        stq [$24]       ; Q through a 32-bit pointer
```

### WDC 65802 and 65816

Both use the same instruction set. The 65802 has a narrower external
address bus. Both start with eight-bit immediate widths in the assembler.
Use `.a8` or `.a16` for accumulator operations and `.i8` or `.i16` for
index operations. The latter also accept `.x8` and `.x16`. The declarations
emit no code. By default only declarations change the immediate widths.

Use `.smart on` or `.smart` to follow constant `REP` and `SEP` masks in
source order. Bit 5 controls accumulator width and bit 4 controls index
width. A forward mask produces a warning and leaves both widths as they
were. `.smart off` stops tracking and keeps the current widths. Explicit
width declarations work in either mode. Use them after a jump, status
restore or mode change if runtime widths differ from the last declaration.

```asm
        .smart on
        rep #$30        ; 16-bit accumulator and index registers
        lda #$1234
        ldx #$0042
        sta $123456,x
        lda [4],y
        mvn #$01,#$02
        sep #$20        ; 8-bit accumulator, 16-bit index registers
        .smart off
```

`.setdp $8000` tells the assembler that direct-page register D holds `$8000`.
The declaration does not initialize D. `MVN` and `MVP` accept
`source,destination`. Use an immediate to name a bank or an address to
extract its bank. In both cases the machine instruction stores the
destination bank before the source bank.

## Z80 family

| Target | Other accepted names | Instruction set and syntax |
|---|---|---|
| `z80` | `zilog-z80` | Zilog syntax including indexed operands and index register halves |
| `i8080` | `8080`, `intel-8080` | Intel syntax, including `MOV M,A`, `LXI H,nn` and `JNZ addr` |
| `i8085` | `8085`, `intel-8085` | Intel syntax with `RIM`, `SIM` and ten undocumented 8085 instructions |
| `z180` | `64180`, `hd64180` | `MLT` or `MULT`, `IN0`, `OUT0`, `TST`, `TSTIO`, `SLP` and the `OTIM`/`OTDM` block output instructions |
| `gbz80` | `sm83`, `lr35902`, `gb` | Game Boy SM83, with square brackets or parentheses for memory |
| `rcm2k` | `rcm2`, `rcm2000`, `r2k` | Rabbit 2000 |
| `rcm3k` | `rcm3`, `rcm3000`, `rcm3000a`, `r3k` | Rabbit 3000 including the 3000A extensions |
| `rcm4k` | `rcm4`, `rcm4000`, `r4k` | Rabbit 4000 native mode |

The original Z80 target accepts the undocumented indexed CB forms with
a second destination register. For example, `rlc (ix+5),a` rotates a byte
in memory and copies the result into A. `RES` and `SET` support the same
writeback, while `BIT` only tests flags. GNU as enables these forms with
`-march=z80+xdcb`. The undocumented `SLL` also accepts `SLI` and `SL1`.

The 8080 and 8085 accept Intel's case-insensitive word operators in the
`8bit` dialect. In decreasing precedence, the groups are `HIGH LOW`,
`MOD SHL SHR` (with `* /`), addition and subtraction, `EQ NE LT LE GT GE`,
`NOT`, `AND`, then `OR XOR`. Word comparisons treat their inputs as unsigned
16-bit values and return `0FFFFH` for true or 0 for false. Shifts insert
zeros and discard bits shifted out of the word. Byte operands accept
−256 through 255, including the 16-bit spellings `0FF00H` through `0FFFFH`.
See Intel’s [8080/8085 Assembly Language Programming Manual](https://bitsavers.trailing-edge.com/components/intel/MCS80/9800301D_8080_8085_Assembly_Language_Programming_Manual_May81.pdf),
pages 2-12 through 2-16. Arithmetic on absolute expressions wraps after
each operation. For example, `(0FFFFH + 5) / 2` gives 2. Division uses
unsigned words. Literals and final byte fields retain their range checks.

Inside a named Intel macro, `NUL` tests the argument text, including
concatenated arguments (manual p. 5-11). Omitted positions and `''` are
empty. A quoted space is an actual character. Use `&` to join a parameter
to surrounding text or to expand it inside a quoted string.

```asm
LOADOPT MACRO R,VAL
        IF NUL VAL
        EXITM
        ENDIF
        MVI R,VAL
        ENDM
        LOADOPT B,
        LOADOPT C,7
```

Only the second call emits bytes, `0e 07`.

The 8085 additionally accepts `DSUB`, `ARHL`, `RDEL`, `LDHI`, `LDSI`,
`RSTV`, `SHLX`, `LHLX`, `JX5` and `JNX5`. The last two also accept
`JK` and `JNK`. These are undocumented silicon operations, and code
intended for Intel 8080 compatibility should avoid them.

### Game Boy

```asm
        ld a,[hl+]      ; also ldi a,(hl)
        swap a
        ldh [$ff42],a   ; also ldh ($42),a
        ld hl,sp-4
        add sp,4
        reti
```

`LDH` accepts a high-page address, an eight-bit offset or register C. Use
`LD` for a full 16-bit address. The SP displacements are signed. Z80 index
registers, ED instructions and tests for sign or parity are unavailable.

### Rabbit

Use `ALTD` or a prime on a destination register to address the alternate
register set. `IOI` and `IOE` select internal and external I/O. The native
`LD dd',BC` and `LD dd',DE` instructions use their own encodings.
For example, `altd ld de,bc` and `ld de',bc` both select `ed 59`.
The destination may come second, as in `set 3,a'` or `ex de,hl'`.
Use an explicit `ALTD` to redirect only the flags in `altd bit 3,a`
or `altd cp b`. A prime on a source register cannot do this.

`IOI` and `IOE` apply to normal memory accesses and the Rabbit block
transfer instructions. They also redirect the I/O write in the Rabbit
4000 `CBM` instruction. Stack and physical pointer accesses stay in memory.

`LJP` and `LCALL` accept either `page,address` or a packed 24-bit address.
The opcode chart’s `IOIP`, `IOEP`, `IP` and `IPRET` spellings are aliases
for `IOI`, `IOE`, `IPSET` and `IPRES`.

```asm
        ipset 2
        altd ioi ld a,(hl)
        ld de',bc
        ld hl,(sp+3)
        lcall $12,$3456
        ipres
```

Rabbit 4000 mode moves many Z80 register operations to the `$7f` page.
It adds the BCDE and JKHL groups, PW through PZ pointers, physical
`LDF` loads and stores, `LDL`, extended conditions, `JRE`, `LLJP` and `LLCALL`.
`RLA 8,BCDE` and `RRA 8,JKHL` are also spelled `RLB A,BCDE` and
`RRB A,JKHL`. Both spellings work for either register group.

`SJP label` picks a relative `JR` when the destination is in range, an
absolute `JP` for other 16-bit addresses and `LJP` for longer addresses.
This also works for forward labels. Use an explicit jump instruction when
its length must be fixed.

```asm
        ld pw,$12345678
        ld bcde,(pw+3)
        ld jkhl,-1
        xor jkhl,bcde
        ld (sp+4),jkhl
        llcall $1122,$3344
```

Use the 3000 target for legacy Rabbit encodings. The assembler does not
infer the active mode from processor configuration writes. It does not
synthesize calls to runtime helpers for missing Z80 operations.

## Validation and differences between assemblers

[Variant tests](../tests/retro_variants.rs) and
[Rabbit tests](../tests/rabbit.rs) cover CPU selection, addressing
and range checks. The tests walk all 178 documented 65SC02 opcodes, 210
R65C02 opcodes, 212 W65C02 opcodes, 234 HuC6280 opcodes, the complete
256-entry primary pages of the 65CE02, 4510, 45GS02, 65802 and 65816, and all 500 SM83 operations across both pages.

The [Rabbit opcode tests](../tests/rabbit/maps.rs) cover 252 primary-page
entries each on the 2000 and 3000, plus 1,299 native 4000 encodings across
the primary, ED, DD/FD, CB, indexed CB, 6D and 7F pages. Counts exclude
page selectors and repeated encodings for the same operation. The tests
check the entire instruction, including offsets and operand byte order.

The [vasm comparison cases](../tools/vasm-check/cases)
exercise shared syntax for every target above. Some differences have
separate regression tests.

| Source | rsasm bytes | Reason |
|---|---|---|
| `65ce02` `here: bsr here` | `63 fe ff` | The wide displacement is relative to PC + 2. vasm 2.0f rejects this form. |
| `4510` `jsr ($1234,x)` | `23 34 12` | ca65 and 64tass agree on the indexed indirect form. vasm 2.0f rejects it. |
| `gbz80` `stop` | `10 00` | SM83 STOP has a padding byte. vasm emits only the opcode. |
| `gbz80` `ld hl,sp+5` | `f8 05` | This is an SP-relative load. The spelling `ldhl sp,5` also works with vasm. |
| `rcm2k` `ipres` | `ed 5d` | Digi assigns `ed 54`, the vasm result, to `ex (sp),hl`. |
| `rcm2k` `ld a,iir` | `ed 5f` | Digi assigns `ed 57` to `ld a,eir`. |
| `rcm3k` `syscall` | `ed 75` | Digi assigns `ed 65` to the physical store `ldp (mn),hl`. |
| `rcm4k` `xor a` and `or a` | `af` and `b7` | Digi lists these single-byte forms. vasm uses the longer `7f` page forms. |
| `rcm4k` `ld a,a` | `7f 7f` | vasm emits only the page prefix, which would affect the next instruction. |

References include the [W65C816S data sheet](https://www.westerndesigncenter.com/wdc/documentation/w65c816s.pdf),
the [MEGA65 Book, Appendix H](https://mega65.org/upload/mega65-book.pdf),
[Pan Docs](https://gbdev.io/pandocs/CPU_Instruction_Set.html), the Zilog
*Z180 MPU User Manual* and Digi’s
[Rabbit Family Instruction Reference, revision L](https://ftp1.digi.com/support/documentation/0190098_l.pdf).
