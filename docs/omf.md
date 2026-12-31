# OMF objects for x86

[Documentation](README.md) · [NASM syntax](dialects.md#nasm)

Assemble a 16-bit DOS program and link it with [JWlink](https://github.com/Baron-von-Riedesel/JWlink).

```sh
rsasm -d nasm -f obj tools/omf-check/entry.asm -o entry.obj
rsasm -d nasm -f obj tools/omf-check/respond.asm -o respond.obj
jwlink format dos name demo.exe file entry.obj,respond.obj
```

`-f omf` defaults to `i8086`. Use `-f omf16` or `-f omf32` to select the
initial 16-bit or 32-bit target explicitly. Both support mixed-width
segments. With `-d nasm`, `-f obj` selects OMF and `__OUTPUT_FORMAT__`
expands to `obj`. Other dialects retain the generic `obj` alias for ELF.
The Rust API uses `Format::Omf` and `output::omf::build`.

## Segments and frames

```nasm
segment _TEXT public class=CODE use16 align=16
group DGROUP _DATA _BSS
extern print
..start:
    mov ax, seg message
    mov ds, ax
    mov dx, message
    call print
    mov ax, 4c00h
    int 21h

segment _DATA class=DATA
message db 'Hello', 13, 10, '$'
pointer dw message, seg message

segment _BSS class=BSS
buffer resb 512
segment STACK stack class=STACK align=16
resb 1024
```

- `segment` and `section` accept `use16` or `use32`, a class name,
  `private`, `public` (default), `stack` or `common` combination, and
  alignment of 1, 2, 4, 16 or 256 bytes. Reopening a segment restores
  its declared instruction width. `bits` changes the instruction width
  within the segment.
- `absolute=0xb800` places a segment at the specified 16-bit paragraph.
  Use this to describe a fixed area such as a text-mode video buffer.
  Both the segment name and `seg` of a label in it give the fixed selector.
  Omit `align` when using `absolute`.
- `overlay=name` sets the SEGDEF overlay name index. Many linkers ignore
  this metadata. The linker and run-time environment manage overlay loading.
- `group` lists the segments sharing a frame. In the example,
  `seg message` and `DGROUP` both refer to the group selector.
  `message` is an offset from that frame. To address it through the
  segment's own selector, use `_DATA` and `message wrt _DATA`.
- `global` exports a symbol. `extern` imports one and can specify its
  default frame with `extern symbol:wrt DGROUP`. `common symbol 64:near`
  allocates a near communal object. The default is far.
- Direct `call far name` and `jmp far name` generate offset and selector
  fixups. Use a far return for a procedure entered by a far call.
  The special label `..start` supplies the initial CS and IP or EIP.
- NASM storage reservations leave holes in the object. A 16-bit
  segment may span exactly 65536 bytes. A larger segment needs `use32`, which allows
  up to 4 GiB including uninitialized storage.

## DLL imports and exports

Use `extern` for each imported symbol and `global` for each exported
definition. The OMF writer emits Microsoft IMPDEF and EXPDEF comments.

```nasm
segment code class=CODE use32
extern _api
import _api kernel32.dll GetLastError
global _myfunc
export _myfunc MyFunction 7
_myfunc: jmp _api
```

An import's third argument can be an external name, an ordinal from
1 through 65535, or omitted to reuse the internal name. Quote a library
name containing punctuation such as a hyphen. A bare `export func`
exports the definition under its own name. Supply the external name
before any export attributes, even when it matches the internal name.
The attributes are an optional nonzero 16-bit ordinal, `resident`,
`nodata`, and `parm=0` through `parm=31` for a 16-bit call gate.

## Source lines

Add `-g` to generate Microsoft-style `LINNUM` records after instruction
sizes settle. Each entry refers to the source file, segment and byte
offset of an instruction. Offsets are 16 or 32 bits according to the
segment. Macro instructions refer to their call site. `times` has one
entry at the start of a run. Microsoft LINK reserves line 0 and limits
source lines to 32767. An instruction past this limit produces a diagnostic.
OMF has no DWARF output or type information.

## Interoperability

The writer follows the [TIS Portable Formats Specification 1.1](https://refspecs.linuxfoundation.org/elf/TIS1.1.pdf),
Relocatable Object Module Format. It uses Microsoft 32-bit fixup
locations, explicit frames or the target's frame, and addends in data.
COMDAT selection is unsupported.
Use an OMF linker to combine modules. The built-in `--link` handles
[other formats](linking.md).

Run `cargo test --test omf` for record-level checks. With JWlink 2.1
installed, run `cargo build` and `tools/omf-check/run.sh`. Set `JWLINK`
to the linker path if needed. The test checks the linked DOS load
image, MZ relocation sites, fixed selectors for video memory, and PE32
code and data addresses. It also checks imported names, imported ordinals
and the export table of a PE32 DLL.
