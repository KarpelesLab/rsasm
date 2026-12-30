# ARMv8-M and ARMv8.1-M

Select `thumb` or use `.thumb` before M-profile code. Use `.arch` or `.cpu`
to select the processor. See [M-profile system registers](architectures.md#thumb-m-profile-registers)
for special registers and security instructions.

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
