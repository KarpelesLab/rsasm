# Comparing flat images with vasm

Run `tools/oracles/build.sh vasm-all` to install the checksum-pinned vasm
2.0f tools locally. Run `tools/vasm-check/run.sh` to compare every program,
or pass one or more names, e.g. `tools/vasm-check/run.sh jaguar-gpu sweet16`.
Set `RSASM_ORACLES` to share the installation between checkouts. A missing
tool, failed assembly, empty image or byte mismatch fails the run.

Each `cases/<target>.args` contains the vasm CPU, syntax and optional flags
on one line. Each field is a whitespace-separated argument. The program
is `<target>.s`. When the syntax differs, use an equivalent
`<target>.rsasm.s` for rsasm. Extra rsasm arguments go in `<target>.opts`.
The target name is passed to `rsasm -a`. CI builds the CPU and syntax
combinations in the fixtures.

Differences require investigation against the processor documentation.
Keep independent instruction and rejection tests in `tests/`. For example,
vasm 2.0f encodes the SWEET16 branch operand directly, so that fixture
subtracts the address of the following instruction. rsasm computes the
displacement from a destination label. The Jaguar manual specifies
`MIRROR Rn` on the DSP (revision 8, page 104). The Rust suite checks
that encoding separately because vasm 2.0f rejects this spelling.

The PDP-11 comparison includes EIS `XOR` and `SOB` and all four FIS
operations. The Rust tests check the other EIS operations directly.
For `MUL R0,R1`, the [PDP-11/40 handbook](https://bitsavers.org/pdf/dec/pdp11/handbooks/PDP-11_40_Processor_Handbook_1972.pdf)
puts the destination register in bits 8 through 6 and the source
specifier in bits 5 through 0. This gives octal `070100`.
vasm 2.0f emits `070001` and similarly exchanges fields on `DIV`,
`ASH` and `ASHC`.
