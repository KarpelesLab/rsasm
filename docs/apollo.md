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
