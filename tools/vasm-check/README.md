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
