# Multi-architecture files

[Documentation](README.md) · [Project overview](../README.md)

`.arch <name>` switches the target for everything after it, so one file can
hold, say, a boot stub for one CPU and the code it loads for another:

```console
$ cat two.s
        movl    $0x10000, %esp          # x86: `#` starts a comment
        .arch   m68k
        movew   #0x2700, %sr            | m68k: `#` is an immediate, `|` a comment
        .arch   sh
        mov     #1, r0                  ! SuperH: `!` is the comment
$ rsasm -a i386 -f bin --hex two.s
bc 00 00 01 00 46 fc 27 00 e0 01
```

- **Source is read as the target it is for.** The statement after an `.arch`
  is lexed by the new target's rules — its comment characters, and number
  spellings such as RL78's `10H` — whether the switch was in the file itself,
  in a macro expansion or in an included file. The rest of the `.arch` line,
  a trailing comment say, still belongs to the old target. The dialect (`-d`)
  does not change.
- **A macro body is read where it is expanded.** Only where it ends is found by
  the rules in force at `.macro`; the body is kept as text and lexed by the
  rules in force at each expansion, like an included file.
- **An `.arch` that is not assembled does nothing,** whether it is in a false
  conditional or in a macro that is never called.
- **Code keeps its target.** Byte order, branch displacements resolved at the
  end, and the no-ops that pad an alignment are those of the target the code
  was written for, not the one active at the end of the file.
- **The object is for the starting target.** The ELF class, machine and byte
  order are those of `-a`. Code for a different machine, byte order or word
  size can be in it, but cannot be relocated: a reference in that code has to
  resolve within the file.
  Switching to another CPU of the object's own machine (`.arch sh4` in an `sh`
  file) carries over what the ELF header records about the code so far.

Every case in `tools/multiarch-diff/programs.txt` is checked the only way it
can be: the file is split at its `.arch` lines, each part is assembled by its
own target's reference, and rsasm has to produce the concatenation.
