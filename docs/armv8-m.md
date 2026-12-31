# ARMv8-M and ARMv8.1-M

Select `thumb` or use `.thumb` before M-profile code. Use `.arch` or `.cpu`
to select the processor. See [M-profile system registers](architectures.md#thumb-m-profile-registers)
for special registers and security instructions.

## Processor and floating-point selection

An M-profile directive selects the processor's own register banks. Select
`.arch_extension fp` or `.arch_extension fp.dp` on ARMv8-M Mainline to
enable scalar floating-point arithmetic. On ARMv8.1-M Mainline, `mve`
adds integer vectors and `mve.fp` also adds floating-point vector and
scalar single-precision operations. Cortex-M52, Cortex-M55 and Cortex-M85
include MVE with floating point.

The ELF attributes describe the resulting register banks and features.
For example, `-mcpu=cortex-m55+nofp` has integer MVE, while
`-mcpu=cortex-m55+nomve` retains the scalar floating-point unit. A
`-mfpu=` option adds a unit to those features. A later `.fpu` directive
replaces the current scalar unit. Like the command-line option,
`.cpu cortex-m55` followed by `.arch_extension nofp` disables floating
point here. GNU as 2.47 can ignore this particular directive sequence.

## Thumb widths

ARMv8-M Baseline includes the wide unconditional branch and `movw`.
`mov r0, #1`, `mov.w r9, #0xff00` and `ldr r2, =65535` use `movw`
on this profile. `movs r0, #1` still uses the narrow encoding and sets
the flags. On Thumb-1 targets, a negative immediate in `adds` or `subs`
may use the opposite operation when the positive magnitude fits.

An unresolved branch uses the widest available encoding. An explicit
`.n` requests the 16-bit form, with `R_ARM_THM_JUMP11` or
`R_ARM_THM_JUMP8` for an external target. Conditional branches on
ARMv8-M Baseline are limited to a displacement of −256 through 254
bytes from the PC.

The M-profile `cpsie` and `cpsid` instructions take the `i` and `f`
masks. The A-profile abort mask and mode argument are unavailable.

## Register clearing and context transfers

On ARMv8.1-M Mainline, `clrm` clears a nonempty set of registers from
r0–r12, lr and APSR. `vscclrm` clears VPR and optionally a contiguous
range within s0–s31 or d0–d15. Write VPR last. With VPR alone, rsasm
uses GNU as's empty D range. LLVM writes an empty S range.

```asm
clrm {r0-r3, r12, apsr}
vscclrm {s1-s4, vpr}
vstr fpcxt_ns, [sp, #-4]!
vldr fpcxt_ns, [sp], #4
```

System-register `vldr` and `vstr` take FPSCR, FPSCR_NZCVQC, VPR, P0,
FPCXT_NS or FPCXT_S. The last two also accept the spellings FPCXTNS
and FPCXTS. The address may use a constant byte offset from −508 to
508 in steps of four, with optional pre- or post-indexed writeback.
These instructions require ARMv8.1-M Mainline. GNU as 2.47 can silently
wrap larger offsets. rsasm rejects them.

## Low-overhead loops

ARMv8.1-M Mainline supports `dls`, `wls` and both forms of `le`. The count
register is `lr`. A `wls` skips the body when the initial count is zero.

```asm
.thumb
.arch armv8.1-m.main
wls lr, r2, end
body:
    ldr r3, [r0], #4
    str r3, [r1], #4
    le lr, body
end:
```

With `.arch_extension mve`, use `dlstp` and `wlstp` with `.8`, `.16`, `.32`
or `.64` for tail-predicated loops. Close them with `letp lr, body`.
`lctp` clears tail predication.

A numeric operand is a signed byte displacement from the PC, four bytes
past the instruction. Labels may appear before or after the instruction
in the same section. The loop start instruction branches forward and the
end instruction branches backward, each by an even distance of 2 to 4094
bytes. The size suffix `.n` cannot be used.

## Branch future and conditional selection

`bf`, `bfl`, `bfx`, `bflx` and `bfcsel` take a branch location 2 to 30 bytes
ahead of the PC. `bfcsel` takes a second location 2 or 4 bytes past the
first. Use two labels or two numeric displacements for the locations.
An external target on `bf`, `bfl` or `bfcsel` uses `R_ARM_THM_BF16`,
`R_ARM_THM_BF18` or `R_ARM_THM_BF12`, respectively.

`csel`, `csinc`, `csinv` and `csneg` accept `zr` as a source. The aliases
`cset`, `csetm`, `cinc`, `cinv` and `cneg` invert the condition and repeat
a source. These instructions take a condition as their final operand
outside an IT block. Use a condition from `eq` through `le`. GNU as 2.47
also accepts `al` here, which LLVM and rsasm reject.

## Custom Datapath Extension

On ARMv8-M Mainline and ARMv8.1-M Mainline, enable each custom coprocessor
individually with `.arch_extension cdecp0` through `cdecp7` or use a command
line such as `-march=armv8.1-m.main+cdecp0+cdecp7+mve`.

```asm
.thumb
.arch armv8.1-m.main
.arch_extension cdecp0
.arch_extension cdecp7
.arch_extension mve
cx1 p0, r2, #8191
cx2da p7, r10, r11, r3, #322
vcx3 p0, q1, q2, q3, #15
```

`cx1`, `cx2` and `cx3` encode 13, 9 and 6 immediate bits. The `d` suffix
writes a consecutive register pair starting at an even register from r0
to r10. A final `a` selects accumulation and permits a condition in an IT
block. Single core registers may be r0–r12, lr or `apsr_nzcv`.

`vcx1`, `vcx2` and `vcx3` accept S or D registers with ARMv8-M floating
point or MVE. Their immediate fields hold 11, 6 and 3 bits. Q registers
require MVE and allow one additional immediate bit. All register operands
must be from the same bank, within s0–s31, d0–d15 or q0–q7.

A coprocessor selected for CDE cannot also serve ordinary coprocessor
instructions such as `mcr`. LLVM enforces the same restriction. GNU as
2.47 accepts both spellings and can emit a different operation from the
one the source intended.

## MVE vectors and predication

The M-profile vector extension has eight 128-bit registers, q0–q7.
Integer vector operations use `.i8`, `.i16` and `.i32` when signedness
does not matter. Use `.s` or `.u` followed by the element size for
operations with distinct signed and unsigned encodings. Vector floating
point supports `.f16` and `.f32` with `mve.fp`.

```asm
.thumb
.arch armv8.1-m.main
.arch_extension mve
vdup.16 q0, r0
vqadd.s16 q1, q2, q3
vaddlv.s32 r4, r7, q5
vpte.s16 ge, q1, zr
    vaddt.i16 q0, q0, q1
    vsube.i16 q0, q0, q1
```

Reductions that return a pair of core registers take an even low register
and an odd high register. The registers need not be consecutive. For
example, `vaddlv` above places the low half of the sum in r4 and the high
half in r7.

`vcmp` compares two vectors or a vector with a core register or `zr`.
Use `eq` or `ne` for integer equality, `hs` or `hi` for unsigned ordering
and `ge`, `gt`, `le` or `lt` for signed ordering. Floating-point comparisons
accept equality and signed ordering conditions.

`vpt` performs a comparison and starts a block of one to four vector
instructions. `vpst` starts a block using the current predicate, for
example after `vctp.32 r0`. The first instruction takes a `t` suffix.
Each additional `t` or `e` on the block opener specifies the suffix of
one more instruction. Use `t` for matching lanes and `e` for the remaining
lanes. The suffix precedes the element type. Blocks are tracked separately
in each section. An IT block cannot contain a vector operation. Assembly
warns if a written IT, VPT or VPST block is incomplete at the end of a
section. A section switch suspends the block until you return to it.

### Shifts, conversions and complex arithmetic

An immediate left shift takes zero through one less than the element
width. Right shifts and widening left shifts take 1 through the element
width. A narrowing shift takes 1 through half the source width. For
example, `vshllt.u16 q0, q1, #16` uses the full-width widening encoding
and `vqrshrnb.s32 q2, q3, #16` rounds and saturates to 16 bits.

Single-register and long scalar shifts such as `urshr` and `lsll` also
require MVE. These use IT conditions. Immediate counts range from 1 to
32. For `sqrshrl` and `uqrshll`, specify a saturation width of 48 or 64
and a separate count register.

For fixed-point `vcvt` the number of fractional bits ranges from 1 to the
element width. For example, `vcvt.f16.s16 q0, q1, #8` converts signed
16-bit values with eight fractional bits to half precision. The `t` on
`vcvtt.f16.f32` selects the top half. Inside a VPT block add a second
suffix, as in `vcvttt.f16.f32`.

Complex adds take a rotation of 90 or 270 degrees. Complex multiplies
and multiply-accumulates also allow 0 or 180. The increment for `vidup`,
`vddup`, `viwdup` and `vdwdup` is 1, 2, 4 or 8.

### Moves and lane transfers

Integer MVE also supplies transfers to and from the scalar register banks
s0–s31 and d0–d15. A `vmov.f32` immediate into a Q register loads a bit
pattern and needs only integer MVE. Floating-point arithmetic still
requires `mve.fp`.

```asm
vmov.i64 q0, #0xff00ff0000ff00ff
vmov.f32 q1, #-1.9375
vmov.8 q7[15], lr
vmov.s16 r11, q7[7]
vmov r8, r3, q2[3], q2[1]
```

For byte and halfword extraction, use `.s8`, `.s16`, `.u8` or `.u16` to
specify sign or zero extension. Two-lane transfers take 32-bit lanes
from the same Q register in the order `[2], [0]` or `[3], [1]`. Use IT
conditions on lane transfers and VPT conditions on whole-vector moves.

### Vector memory operations

`vldrb`, `vldrh`, `vldrw` and `vldrd` specify the width **in memory**.
Their type suffix specifies the lane width. For example, `vldrh.s32`
sign-extends halfwords to 32 bits. The matching stores narrow in the
other direction. Contiguous accesses use byte, halfword or word memory
elements. A change of width on a contiguous access requires a low core
register r0–r7 as the base.

```asm
vldrh.s32 q5, [r7], #-254
vstrb.16 q7, [r0, #-127]!
vldrh.s32 q3, [r9, q2, uxtw #1]
vstrd.64 q2, [r0, q1, uxtw #3]
vldrw.u32 q5, [q3, #-508]!
```

Immediate displacements are signed byte offsets. Their magnitude must
be a multiple of the memory element size and fit in 127 elements.
Gather and scatter with a scalar base take vector byte offsets or
`uxtw` with a scale of 1, 2 or 3 for halfwords, words or doublewords.
With a vector base, use word or doubleword accesses and an optional
immediate displacement inside the brackets. A gather destination must
differ from the address vector.

Interleaved transfers use `vld20` and `vld21` for two registers or
`vld40` through `vld43` for four, with corresponding `vst` forms.
Specify consecutive Q registers, for example
`vst42.16 {q3,q4,q5,q6}, [r10]!`. These instructions do not take VPT
conditions. SP can be a base without writeback. PC cannot be a base.
