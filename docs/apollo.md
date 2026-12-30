# Apollo AC68080

[Classic processor variants](classic-variants.md) · [Architecture overview](architectures.md)

Use `-a 68080` (also `ac68080` or `apollo68080`). These targets default to
Motorola syntax. Indent instructions and put labels in the first column.
GNU syntax (`-d gas`) prefixes registers with `%`.

The reference here is Apollo's [68080 Programmer's Reference Manual](http://www.apollo-core.com/documentation/AC68080PRM.pdf),
December 2026 edition. Its instruction set varies by FPGA core revision.
Check the core in use before relying on a recent addition.

## Control registers and prefetch

The regular 68060 `MOVEC` controls, including `PCR` at `$808`, remain
available. On the 68080 the following selectors also have names.

| Register | Selector | Purpose |
|---|---|---|
| `CCC` | `$809` | Cycle count |
| `IEP1`, `IEP2` | `$80A`, `$80B` | Instructions executed in each pipe |
| `IEP3` | `$00C` | Third pipe on recent cores, `STH` on earlier ones |
| `ACC0`, `ACC1` | `$81C`, `$81D` | MAC accumulators, **cleared on read** |
| `BPC`, `BPW` | `$80C`, `$80D` | Correct and incorrect branch predictions |
| `DCH`, `DCM` | `$80E`, `$80F` | Data cache hits and misses |
| `STR`, `STC`, `STH`, `STB`, `MWR` | `$00A` through `$00E` | Earlier stall and write counters |

The manual marks the last three rows as legacy counters. Reading a
control register is allowed in user mode on the 68080. Writing requires
supervisor mode. `MOVEC` takes a D or A register and a control register,
in either order.

```asm
        movec ccc,d0
        touch 8(a1,d2.l)
        movec ccc,d1
        sub.l d0,d1
```

`TOUCH` preloads the cache line containing the address. Page 48 mentions
full extensions in the description but specifies a brief extension
without a multiplier in the encoding. rsasm accepts the latter, with
an A base register, a word or long index and a signed byte displacement.

## B registers

The eight B registers hold addresses. Use `MOVEA.L` or `MOVE.L` to load a
B register from memory, a data register or an immediate. Use `LEA (Bn),An`
to copy it to a regular address register. There is no direct B-to-B copy.

```asm
        movea.l #$2000,b2
        lea     8(a0),b3
        load.q  (b2)+,e8
        paddw   4(b3,d1.w*2),e8,e9
        store.q e9,-(b2)
        lea     (b2),a1
```

AMMX memory operands can use a B register wherever they can use an A base
register. This includes the indexed and updating forms. The AMMX address
bit changes only the base. Use an ordinary D or A register as the index.
Predecrement with a B base follows the manual's addressing table on page
50 even though vasm 2.0f rejects it.
