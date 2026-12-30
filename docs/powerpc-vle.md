# PowerPC Variable Length Encoding

[Processor profiles](classic-variants.md#power-and-powerpc) · [Architecture index](architectures.md)

Select `-a ppcvle` or `-a powerpc --mcpu=vle` for big-endian 32-bit
PowerPC code using the VLE instruction set. The target aliases `vle`
and `powerpcvle` also work. Use `se_` for a two-byte instruction and
`e_` for a four-byte instruction. Some ordinary PowerPC instructions
such as `add`, `mr`, `mflr` and `mtlr` are also available in this mode.
Choose the form explicitly. For example, write `se_blr` for a return
and `se_li` or `e_li` for a load immediate.

~~~asm
        .text
        .globl sum
sum:
        se_li   5,0
        se_cmpi 4,0
        se_beq  done
loop:
        se_lwz  6,0(3)
        se_add  5,6
        se_addi 3,4
        se_subi. 4,1
        se_bne  loop
done:
        se_mr   3,5
        se_blr
~~~

Save the example as `sum.s` and assemble it with `rsasm -a ppcvle -o sum.o sum.s`.
It takes an array address in r3 and the element count in r4 and returns
the sum of the words in r3.

## Operand ranges

| Field | Accepted values |
|---|---|
| Short-form GPR | r0 through r7 and r24 through r31 |
| Alternate register in `se_mtar` and `se_mfar` | r8 through r23 |
| `se_li` | 0 through 127 |
| `se_addi`, `se_subi`, `se_subi.` and `se_cmpli` | 1 through 32 |
| `se_lbz`, `se_stb` | Byte offsets 0 through 15 |
| `se_lhz`, `se_sth` | Even byte offsets 0 through 30 |
| `se_lwz`, `se_stw` | Byte offsets 0 through 60 in steps of 4 |
| Update and multiple-register memory forms | Byte offsets −128 through 127 |
| `e_li` | −524288 through 524287 |
| `e_lis` | 0 through 65535 |
| `e_cmpwi` and conditional branches with a field operand | cr0 through cr3 |

`e_addi`, `e_ori` and other scaled-immediate instructions place one byte
at a selected position in a 32-bit word. The remaining bytes must be
uniformly zero or uniformly 0xff. Examples include `0xab0000` and
`0xffabffff`. For an arbitrary signed 16-bit addend use `e_add16i`.

A load or store with update needs a nonzero base register. An update
load also needs distinct destination and base registers. For `e_lmw`
the base must lie outside the loaded register range. rsasm checks
the invalid forms listed in the [NXP VLE programming manual](https://www.nxp.com/docs/en/reference-manual/VLEPEM.pdf),
including cases that GNU as accepts.

## Branches, sections and relocations

Branches accept a label or a signed byte displacement from the start
of the instruction. The target must be halfword-aligned. Use a longer
form when a branch would exceed its range.

| Form | Byte displacement | ELF relocation |
|---|---|---|
| `se_b`, `se_bl` and short conditional branches | −256 to 254 | `R_PPC_VLE_REL8` |
| `e_bc` and its aliases | −32768 to 32766 | `R_PPC_VLE_REL15` |
| `e_b`, `e_bl` | −16777216 to 16777214 | `R_PPC_VLE_REL24` |

Place VLE code and ordinary PowerPC code in separate sections. When
assembling with `-a ppc603`, for example, use a saved processor choice
to enclose the VLE section.

~~~asm
        .text
        blr
        .machine push
        .machine vle
        .section .vle_text,"axv",@progbits
        se_nop
        .p2align 2
        se_blr
        .machine pop
        .text
        nop
~~~

rsasm marks VLE sections with `SHF_PPC_VLE`. The `v` flag is optional
when assembling VLE instructions. It also allows a section of raw
halfwords to carry the flag. Code alignment uses `se_nop`. A
`.PPC.EMB.apuinfo` note records the auxiliary processor units used
by the embedded code in first-use order.

Use `@l`, `@h` or `@ha` to select a halfword in a split immediate.
The corresponding small data forms are `@sdarel@l`, `@sdarel@h`
and `@sdarel@ha`. On `e_li` the selected halfword is sign-extended
to 20 bits. To load an ordinary address, use `e_lis 3,item@h` followed
by `e_or2i 3,item@l`. Negated split immediates need a constant.

With `e_add16i` or its alias `e_la`, `@sda21` and `@sda21@l` let
the linker change an add into a load immediate. On loads and stores
such as `e_lwz 3,item@sda21(0)`, rsasm follows the
[NXP VLE ABI supplement, Table 2-5](https://www.nxp.com/docs/en/supporting-information/VLEPIM.pdf#page=22)
and writes `R_PPC_EMB_SDA21`. GNU as 2.47 writes `R_PPC_VLE_SDA21`
for these loads and stores as well.

## Verification

Run `cargo test --test powerpc_vle` for the encoding and object tests.
With the [cross assemblers](../tools/oracles/build.sh) installed, run
`tools/xas-diff/run.sh ppcvle` to compare the 250 generated VLE
forms, example programs and relocation cases against GNU as.
