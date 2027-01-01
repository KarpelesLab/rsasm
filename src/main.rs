//! The `rsasm` command line driver.

mod response;

use rsasm::arch::{self, CpuOption, TargetFlag};
use rsasm::assembler::{Assembler, DebugCompression, ImplicitIt, Options, RelocSectionSym};
use rsasm::lexer::Dialect;
use rsasm::output::{self, Format, LinkImage};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
rsasm - a multi-syntax, multi-architecture assembler

usage: rsasm [options] [input.s ...]

options:
  @file              read additional arguments from a response file
  -                  read standard input (also the default with no files)
  -v, -V             print the version to stderr and continue
      --version      print the version and exit
  -W, --no-warn      suppress assembly warnings
      --warn         restore assembly warnings
      --warn-truncate
                     warn and truncate oversized GNU integer data constants
      --fatal-warnings
                     fail assembly if any warnings are issued
  --                 treat all following arguments as input paths
  -o <file>          write output to <file> (default: a.out), or - for stdout
  -a, --arch <name>  target architecture (default: the host, if supported),
                     or a target triple: `x86_64-apple-macos` also picks
                     Mach-O output, `x86_64-pc-windows-msvc` PE/COFF.
                     A Darwin triple can also set the deployment target,
                     e.g. `x86_64-apple-macos10.6`, `arm64-apple-ios17`
                     or `arm64-apple-ios17-simulator`
      --32, --64, --x32
                     select i386, x86-64 or the x32 ABI, as requested by GCC
  -L, --keep-locals  retain named .L locals in ELF (use the long form with --link)
      --strip-local-absolute
                     drop unneeded local absolute symbols from ELF
      --elf-stt-common=yes|no
                     emit ELF common blocks as STT_COMMON or STT_OBJECT (default)
      --sectname-subst
                     expand %S to the current section in GNU ELF section names
      --alternate    start in GNU .altmacro mode
      --reloc-section-sym=all|internal|none
                     replace eligible local ELF relocation targets with section
                     symbols for all labels (default), internal labels or none
      --size-check=error|warning
                     diagnose nonconstant ELF .size expressions (default error)
      --no-pad-sections
                     omit optional padding at the end of a section
      --noexecstack, --execstack
                     ELF: mark whether the object needs an executable stack
  -f, --format <fmt> output format: elf (default), elf32, elf64, elfx32, coff,
                     win64, win32, macho, vobj, o65, omf, omf16, omf32, bin or ihex.
                     NASM also accepts obj for OMF. An explicit word size
                     must agree with the selected architecture
  -mbig-obj          force COFF BigObj output (automatic above 65,279 sections)
  -s, --syntax <s>   initial operand syntax: att (default) or intel
  -d, --dialect <d>  source dialect: gas, nasm, motorola, renesas (CA78K0),
                     ccrl (Renesas CC-RL), ccrh (Renesas CC-RH),
                     ccrx (Renesas CC-RX), avrasm2 (Microchip AVR),
                     macro11 (DEC PDP-11)
                     or 8bit (e.g. 6502, Z80, 6809)
                     (default: the architecture's usual one)
      --march=<name> select the instruction set on targets with CPU profiles
                     (e.g. armv4t, armv9.5-a+sve2+nolse, 68040 or booke).
                     The GNU spelling -march=<name> also works
      --mcpu=<name>  select a processor for the current target. This takes
                     precedence over --march
      --mfpu=<name>  ARM: the floating-point and SIMD unit, `neon-vfpv4`
      --mimplicit-it=<m>
                     ARM: when a conditional Thumb instruction with no `it`
                     block of its own gets one made up for it -- never, arm
                     (default), thumb or always -- spelled as GNU as spells
                     it, `-mimplicit-it=<m>`, as well
  -O, -O0, -O1, -O2, -Os
                     x86: basic, off (default), basic, speed or size rewrites
  -msyntax=att|intel x86: set operand order, requiring % on registers
  -mnaked-reg        x86: allow registers without %
  -mindex-reg        x86: allow the EIZ and RIZ pseudo-index registers
  -muse-unaligned-vector-move
                     x86: use unaligned SIMD move instructions
  -madd-bnd-prefix   x86: prefix near branches with BND
  -mshared           x86: keep relocations on jumps to preemptible globals
  -momit-lock-prefix=yes|no
                     x86: omit explicit LOCK prefixes (default no)
  -mfence-as-lock-add=yes|no
                     x86: use a locked stack add for memory fences (default no)
  -mrelax-relocations=yes|no
                     Allow the linker to relax x86 GOT references (default yes)
  -mrelax, -mno-relax
                     RISC-V: enable (default) or disable linker relaxation
  -mcsr-check, -mno-csr-check
                     RISC-V: warn about unavailable or read-only CSRs (off by default)
  -fpic, -fno-pic    RISC-V: use GOT loads for `la` or direct PC-relative
                     addresses (default). -fPIC is also accepted
  -TSO, -PSO, -RMO   SPARC V9: ELF memory ordering (default TSO)
  -pid[=16|32], -nouse_pid_register, -fint_register=<0..4>
                     RX: enable or reserve the PID register (R13 down to R9)
  -mgcc-isr          AVR: synthesize interrupt prologues and epilogues
  -mall-opcodes      AVR: accept instructions outside the selected core
  -mrmw              AVR: enable atomic read-modify-write instructions
  -mno-skip-bug      AVR: suppress skip-over-two-word warnings
  -mno-wrap          AVR: reject out-of-range relative jumps and calls
  -mlink-relax, -mno-link-relax
                     AVR: prepare objects for linker relaxation (default on)
  -mno-dollar-line-separator
                     AVR: allow $ in names instead of separating statements
  -mn / -mN          MSP430: insert NOPs around interrupt changes (default off)
  -my / -mY          MSP430: warn about these NOPs (default on)
  -mu / -mU          MSP430: include uncertain interrupt changes (default on)
  -msilicon-errata=<list>, -msilicon-errata-warn=<list>
                     MSP430: fix or warn for CPU4, CPU8, CPU11, CPU12,
                     CPU13 and CPU19 (comma-separated)
  -mP, -mQ           MSP430: accept polymorphic branches (default) and
                     optionally shorten branches and MOVX.A instructions
  -mmcu=<device>     AVR or MSP430: select a core by device name
  -ml                MSP430: large code and data models (default small)
  -mdata-region=<r>  MSP430: lower (default), upper, either or none
  -mabi=<abi>        MIPS ABI, 32 (o32), n32 or 64 (n64)
  -mips<isa>         MIPS ISA, e.g. -mips32r2 or -mips64r6
  -msoft-float       MIPS floating-point ABI, also -mhard-float,
                     -msingle-float, -mdouble-float, -mfp32, -mfp64, -mfpxx
  -KPIC              MIPS: use GOT loads and indirect calls
                     SPARC: select GOT and PLT relocations (also -K PIC)
  -I <dir>           add <dir> to the .include search path
  -D <sym>[=<val>]   define <sym> before assembling (default value 1)
      --defsym <sym>=<val>
                     define a symbol before assembling
      --base <addr>  base address for `bin` and `ihex` output (default 0)
      --hex          print the output as hex instead of writing a file
  -g                 write source lines as DWARF or OMF LINNUM records
      --gdwarf-<n>, -gdwarf-<n>
                     the same, as DWARF version <n> (2 to 5). The version
                     also applies to `.loc` source
      --gdwarf-sections
                     split ELF line programs by code section for GNU ld
      --gdwarf-cie-version=<n>
                     choose DWARF frame CIE version 1, 3 or 4
      --gsframe[=yes|no], --gsframe-3
                     generate SFrame v3 stack traces from x86-64 ELF CFI
      --dwarf64      use 64-bit DWARF offsets (64-bit ELF or Mach-O,
                     version 3 or newer). --dwarf32 restores the default
      --debug-names  index source labels and functions in DWARF 5
      --debug-macro  record macro definitions and includes in DWARF 5
      --debug-prefix-map OLD=NEW
                     replace a directory prefix in generated DWARF paths
      --compress-debug-sections[=<type>]
                     compress ELF debug sections with zlib (default for
                     this flag), zlib-gabi, zlib-gnu, zstd or none
      --nocompress-debug-sections
                     disable debug compression (default)
      --list-arch    list the architectures this build supports
      --no-color     do not colorize diagnostics
  -h, --help         show this message

linking (ELF, PE/COFF and Mach-O):
      --link         link assembled objects in memory
      --oformat <fmt>
                     link ELF to binary, ihex, srec or amigahunk (m68k)
                     -f bin, ihex, srec and hunk also work with --link
  -T, --script <file>
                     apply a linker script to ELF input
      --gc-sections  discard unreferenced sections during linking
  -e, --entry <sym>  entry symbol (ELF: _start, Mach-O: _main, PE: CRT startup)
  -l <name>          link against lib<name>; `-l:<file>` names a file in the
                     search path, which is how `crt1.o` is reached
  -L <dir>           add <dir> to the library search path
      --dynamic-linker <path>
                     record <path> as the program interpreter
      -shared        link a shared library, DLL or dylib
      -bundle        link a Mach-O bundle
      -pie           link a position-independent executable
";

/// What `--link` and the options around it asked for.
///
/// The parser accepts them whether or not this build has the `link`
/// feature, so that a build without it can say so plainly rather than
/// report an unknown option.
#[cfg_attr(not(feature = "link"), allow(dead_code))]
#[derive(Default)]
struct Link {
    wanted: bool,
    image: Option<LinkImage>,
    scripts: Vec<PathBuf>,
    gc_sections: bool,
    entry: Option<String>,
    libraries: Vec<String>,
    search_paths: Vec<PathBuf>,
    dynamic_linker: Option<PathBuf>,
    shared: bool,
    bundle: bool,
    pie: bool,
}

struct Args {
    inputs: Vec<PathBuf>,
    output: PathBuf,
    arch: Option<String>,
    format: Format,
    options: Options,
    defines: Vec<(String, String)>,
    hex: bool,
    color: bool,
    warnings: bool,
    fatal_warnings: bool,
    link: Link,
    /// Whether `-d` was given; otherwise the architecture picks.
    dialect_given: bool,
    /// The word size `-f elf32`, `-f elf64`, `-f win32` or `-f win64` named,
    /// which picks the architecture when `-a` does not.
    format_bits: Option<u8>,
    /// Whether `-f` was given; otherwise a Darwin target triple picks Mach-O.
    format_given: bool,
}

/// Which target-selecting option this argument is, and what it names.
/// Spelled as GNU as spells them, with the long form the options written out
/// in `USAGE` also have.
fn cpu_option(arg: &str) -> Option<(CpuOption, &str)> {
    if arg.starts_with("-mips") {
        return Some((CpuOption::Arch, &arg[1..]));
    }
    if let Some(option) = match arg {
        "-msoft-float" => Some("softfloat"),
        "-mhard-float" => Some("hardfloat"),
        "-msingle-float" => Some("singlefloat"),
        "-mdouble-float" => Some("doublefloat"),
        "-mfp32" => Some("fp=32"),
        "-mfp64" => Some("fp=64"),
        "-mfpxx" => Some("fp=xx"),
        "-modd-spreg" => Some("oddspreg"),
        "-mno-odd-spreg" => Some("nooddspreg"),
        _ => None,
    } {
        return Some((CpuOption::Fpu, option));
    }
    for (flag, opt) in [
        ("march=", CpuOption::Arch),
        ("mcpu=", CpuOption::Cpu),
        ("mfpu=", CpuOption::Fpu),
    ] {
        for lead in ["-", "--"] {
            if let Some(name) = arg.strip_prefix(lead).and_then(|a| a.strip_prefix(flag)) {
                return Some((opt, name));
            }
        }
    }
    None
}

/// Applies a builder method to the options in place, since [`Options`]'s
/// builders take and return the whole value.
fn edit(o: &mut Options, f: impl FnOnce(Options) -> Options) {
    *o = f(std::mem::take(o));
}

fn main() -> ExitCode {
    let args = std::env::args_os()
        .skip(1)
        .map(|s| {
            s.into_string()
                .map_err(|s| format!("argument is not valid UTF-8: {s:?}"))
        })
        .collect::<Result<Vec<_>, _>>();
    let parsed = match args
        .and_then(response::expand)
        .and_then(|args| parse_args(&args))
    {
        Ok(None) => return ExitCode::SUCCESS,
        Ok(Some(a)) => a,
        Err(msg) => {
            eprintln!("rsasm: {msg}");
            eprintln!("try `rsasm --help`");
            return ExitCode::from(2);
        }
    };
    match run(parsed) {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("rsasm: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn parse_args(args: &[String]) -> Result<Option<Args>, String> {
    let mut a = Args {
        inputs: Vec::new(),
        output: PathBuf::from("a.out"),
        arch: None,
        format: Format::Elf,
        options: Options::new(),
        defines: Vec::new(),
        hex: false,
        color: std::io::IsTerminal::is_terminal(&std::io::stderr()),
        warnings: true,
        fatal_warnings: false,
        link: Link::default(),
        dialect_given: false,
        format_bits: None,
        format_given: false,
    };
    let mut base = None;
    let mut obj_alias = false;
    let mut format_image = None;
    let mut mips_abi = None;
    let mut x86_mode = None;
    let mut elfx32 = false;
    let mut execstack = None;
    // The original linker interface takes -L DIR even before --link.
    let linking = args
        .iter()
        .take_while(|s| *s != "--")
        .any(|s| s == "--link");
    let mut elf_symbols = false;
    let mut kpic = false;
    let mut i = 0;
    // A value may be written `-o x`, `-ox` or `--out=x`.
    let next = |i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| format!("`{flag}` needs a value"))
    };
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            a.inputs.extend(args[i + 1..].iter().map(PathBuf::from));
            break;
        }
        // GNU as's spellings for what the target is: what a build system
        // written against `arm-none-eabi-as` or `aarch64-elf-as` passes.
        if let Some((opt, name)) = cpu_option(arg) {
            edit(&mut a.options, |o| o.with_cpu_option(opt, name));
            i += 1;
            continue;
        }
        #[cfg(feature = "x86")]
        if let Some(value) = arg
            .strip_prefix("-mrelax-relocations=")
            .or_else(|| arg.strip_prefix("--mrelax-relocations="))
        {
            let enabled = match value.to_ascii_lowercase().as_str() {
                "yes" => true,
                "no" => false,
                _ => return Err(format!("invalid `{arg}`, expected yes or no")),
            };
            edit(&mut a.options, |o| {
                o.with_target_flag(TargetFlag::X86RelaxRelocations(enabled))
            });
            i += 1;
            continue;
        }
        #[cfg(feature = "x86")]
        if let Some(flag) = arch::X86Flag::parse(arg)? {
            edit(&mut a.options, |o| {
                o.with_target_flag(TargetFlag::X86(flag))
            });
            i += 1;
            continue;
        }
        #[cfg(feature = "rx")]
        if let Some(flag) = arch::RxFlag::parse(arg)? {
            edit(&mut a.options, |o| o.with_target_flag(TargetFlag::Rx(flag)));
            i += 1;
            continue;
        }
        #[cfg(feature = "avr")]
        if let Some(flag) = arch::AvrFlag::parse(arg) {
            edit(&mut a.options, |o| {
                o.with_target_flag(TargetFlag::Avr(flag))
            });
            i += 1;
            continue;
        }
        #[cfg(feature = "msp430")]
        if let Some(flag) = arch::Msp430Flag::parse(arg)? {
            edit(&mut a.options, |o| {
                o.with_target_flag(TargetFlag::Msp430(flag))
            });
            i += 1;
            continue;
        }
        match arg {
            "--version" => {
                println!("rsasm {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-v" | "-V" | "-version" => eprintln!("rsasm {}", env!("CARGO_PKG_VERSION")),
            "-W" | "--no-warn" => a.warnings = false,
            "--warn" => a.warnings = true,
            "--warn-truncate" => edit(&mut a.options, |o| o.with_warn_truncate(true)),
            "--fatal-warnings" => a.fatal_warnings = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(None);
            }
            "--list-arch" => {
                for n in arch::available() {
                    println!("{n}");
                }
                return Ok(None);
            }
            "-o" => a.output = PathBuf::from(next(&mut i, "-o")?),
            "-a" | "--arch" => a.arch = Some(next(&mut i, arg)?),
            "--32" => x86_mode = Some("i386"),
            "--64" => x86_mode = Some("x86-64"),
            "--x32" => x86_mode = Some("x32"),
            "--noexecstack" | "--execstack" => execstack = Some(arg == "--execstack"),
            "-f" | "--format" => {
                let v = next(&mut i, arg)?;
                format_image = LinkImage::from_name(&v);
                a.format = match Format::from_name(&v) {
                    Some(format) => format,
                    None if format_image.is_some() => Format::Elf,
                    None => return Err(format!("unknown format `{v}`")),
                };
                a.format_given = true;
                obj_alias = v == "obj";
                elfx32 = v == "elfx32";
                a.format_bits = match v.as_str() {
                    "omf16" => Some(16),
                    "elf32" | "win32" | "omf32" => Some(32),
                    "elf64" | "win64" | "macho64" => Some(64),
                    _ => None,
                };
            }
            "-s" | "--syntax" => {
                let v = next(&mut i, arg)?;
                let syntax = match v.as_str() {
                    "att" | "at&t" => arch::Syntax::Att,
                    "intel" => arch::Syntax::Intel,
                    _ => return Err(format!("unknown syntax `{v}`")),
                };
                edit(&mut a.options, |o| o.with_syntax(syntax));
            }
            "-d" | "--dialect" => {
                let v = next(&mut i, arg)?;
                let dialect = Dialect::from_name(&v).ok_or_else(|| {
                    format!(
                        "unknown dialect `{v}`; expected gas, nasm, motorola, renesas, ccrl, ccrh, ccrx, avrasm2, macro11 or 8bit"
                    )
                })?;
                edit(&mut a.options, |o| o.with_dialect(dialect));
                a.dialect_given = true;
            }
            #[cfg(feature = "sparc")]
            "-TSO" | "--TSO" | "-PSO" | "--PSO" | "-RMO" | "--RMO" => {
                use arch::SparcMemoryModel;
                let model = match arg {
                    "-TSO" | "--TSO" => SparcMemoryModel::Tso,
                    "-PSO" | "--PSO" => SparcMemoryModel::Pso,
                    _ => SparcMemoryModel::Rmo,
                };
                edit(&mut a.options, |o| {
                    o.with_target_flag(TargetFlag::SparcMemoryModel(model))
                });
            }
            "-mbig-obj" | "--mbig-obj" => edit(&mut a.options, |o| o.with_coff_bigobj(true)),
            "-mrelax" | "--mrelax" | "-mno-relax" | "--mno-relax" => {
                let enabled = matches!(arg, "-mrelax" | "--mrelax");
                edit(&mut a.options, |o| {
                    o.with_target_flag(TargetFlag::Relax(enabled))
                });
            }
            "-mcsr-check" | "--mcsr-check" | "-mno-csr-check" | "--mno-csr-check" => {
                let enabled = matches!(arg, "-mcsr-check" | "--mcsr-check");
                edit(&mut a.options, |o| {
                    o.with_target_flag(TargetFlag::CsrCheck(enabled))
                });
            }
            "-32" | "-mabi=32" | "-mabi=o32" => mips_abi = Some("mips"),
            "-n32" | "-mabi=n32" => mips_abi = Some("mipsn32"),
            "-64" | "-mabi=64" | "-mabi=n64" => mips_abi = Some("mips64"),
            "-fpic" | "-fPIC" | "--fpic" | "--fPIC" | "-fno-pic" | "--fno-pic" | "-KPIC" | "-K" => {
                if arg == "-K" && next(&mut i, "-K")? != "PIC" {
                    return Err("expected PIC after -K".into());
                }
                kpic |= matches!(arg, "-KPIC" | "-K");
                let enabled = !arg.ends_with("no-pic");
                edit(&mut a.options, |o| {
                    o.with_target_flag(TargetFlag::Pic(enabled))
                });
            }
            "-I" => {
                let dir = PathBuf::from(next(&mut i, "-I")?);
                edit(&mut a.options, |o| o.with_include_path(dir));
            }
            "-D" => {
                let v = next(&mut i, "-D")?;
                match v.split_once('=') {
                    Some((k, val)) => a.defines.push((k.to_string(), val.to_string())),
                    None => a.defines.push((v, "1".to_string())),
                }
            }
            _ if arg == "--defsym" || arg.starts_with("--defsym=") => {
                let def = match arg.strip_prefix("--defsym=") {
                    Some(def) => def,
                    None => &next(&mut i, arg)?,
                };
                let (name, value) = def
                    .split_once('=')
                    .filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
                    .ok_or("`--defsym` needs NAME=VALUE")?;
                a.defines.push((name.to_string(), value.to_string()));
            }
            "--base" => {
                let v = next(&mut i, "--base")?;
                let n =
                    parse_int(&v).ok_or_else(|| format!("`--base` needs a number, got `{v}`"))?;
                base = Some(n);
            }
            "--hex" => a.hex = true,
            "-g" | "--gen-debug" => edit(&mut a.options, |o| {
                o.with_default_dwarf_version().with_debug_source(true)
            }),
            "--gdwarf-2" | "--gdwarf-3" | "--gdwarf-4" | "--gdwarf-5" | "-gdwarf-2"
            | "-gdwarf-3" | "-gdwarf-4" | "-gdwarf-5" => {
                edit(&mut a.options, |o| o.with_debug_source(true));
                if let Ok(v) = arg[arg.len() - 1..].parse() {
                    edit(&mut a.options, |o| o.with_dwarf_version(v));
                }
            }
            "--gdwarf-sections" | "-gdwarf-sections" => {
                edit(&mut a.options, |o| o.with_dwarf_sections(true))
            }
            "--gsframe" | "-gsframe" | "--gsframe-3" | "-gsframe-3" | "--gsframe=yes"
            | "-gsframe=yes" => edit(&mut a.options, |o| o.with_sframe(true)),
            "--gsframe=no" | "-gsframe=no" => edit(&mut a.options, |o| o.with_sframe(false)),
            _ if arg.starts_with("--gsframe") || arg.starts_with("-gsframe") => {
                return Err(format!(
                    "invalid SFrame option `{arg}`, expected --gsframe[=yes|no] or --gsframe-3"
                ));
            }
            _ if matches!(
                arg.split('=').next(),
                Some("--gdwarf-cie-version" | "-gdwarf-cie-version")
            ) =>
            {
                let value = match arg.split_once('=') {
                    Some((_, value)) => value,
                    None => &next(&mut i, arg)?,
                };
                let version = match value.parse::<u8>() {
                    Ok(v @ (1 | 3 | 4)) => v,
                    _ => {
                        return Err(format!(
                            "invalid --gdwarf-cie-version `{value}`, expected 1, 3 or 4"
                        ));
                    }
                };
                edit(&mut a.options, |o| o.with_dwarf_cie_version(version));
            }
            "--dwarf64" | "-dwarf64" | "-gdwarf64" => {
                edit(&mut a.options, |o| o.with_dwarf64(true))
            }
            "--dwarf32" | "-dwarf32" | "-gdwarf32" => {
                edit(&mut a.options, |o| o.with_dwarf64(false))
            }
            "--debug-names" => edit(&mut a.options, |o| o.with_debug_names(true)),
            "--debug-macro" | "-g3" => edit(&mut a.options, |o| o.with_debug_macro(true)),
            _ if arg == "--debug-prefix-map" || arg.starts_with("--debug-prefix-map=") => {
                let map = match arg.strip_prefix("--debug-prefix-map=") {
                    Some(map) => map,
                    None => &next(&mut i, arg)?,
                };
                let (old, new) = map
                    .split_once('=')
                    .ok_or("`--debug-prefix-map` needs OLD=NEW")?;
                edit(&mut a.options, |o| o.with_debug_prefix_map(old, new));
            }
            "--compress-debug-sections" => {
                edit(&mut a.options, |o| {
                    o.with_debug_compression(DebugCompression::Zlib)
                });
            }
            "--nocompress-debug-sections" => {
                edit(&mut a.options, |o| {
                    o.with_debug_compression(DebugCompression::None)
                });
            }
            _ if arg.starts_with("--compress-debug-sections=") => {
                let name = arg.split_once('=').unwrap().1;
                let mode = DebugCompression::from_name(name).ok_or_else(|| {
                    format!("unknown debug compression `{name}`, expected none, zlib, zlib-gabi, zlib-gnu or zstd")
                })?;
                edit(&mut a.options, |o| o.with_debug_compression(mode));
            }
            "--no-color" => a.color = false,
            "--alternate" => edit(&mut a.options, |o| o.with_alternate(true)),
            "--sectname-subst" => edit(&mut a.options, |o| o.with_sectname_subst(true)),
            "--no-pad-sections" | "-no-pad-sections" => {
                edit(&mut a.options, |o| o.with_pad_sections(false));
            }
            "--size-check=warning" | "--size-check=error" => {
                elf_symbols = true;
                edit(&mut a.options, |o| {
                    o.with_warn_size(arg.ends_with("=warning"))
                });
            }
            _ if arg.starts_with("--reloc-section-sym=") => {
                elf_symbols = true;
                let mode = match arg.split_once('=').unwrap().1 {
                    "all" => RelocSectionSym::All,
                    "internal" => RelocSectionSym::Internal,
                    "none" => RelocSectionSym::None,
                    _ => return Err(format!("invalid `{arg}`, expected all, internal or none")),
                };
                edit(&mut a.options, |o| o.with_reloc_section_sym(mode));
            }
            "--link" => a.link.wanted = true,
            _ if arg.starts_with("--oformat=") || arg == "--oformat" => {
                let name = match arg.strip_prefix("--oformat=") {
                    Some(value) => value.to_string(),
                    None => next(&mut i, arg)?,
                };
                a.link.image = Some(
                    LinkImage::from_name(&name)
                        .ok_or_else(|| format!("unknown link output format `{name}`"))?,
                );
            }
            "-T" | "--script" => a.link.scripts.push(next(&mut i, arg)?.into()),
            _ if arg.starts_with("-T") || arg.starts_with("--script=") => {
                let path = arg.strip_prefix("--script=").unwrap_or(&arg[2..]);
                if path.is_empty() {
                    return Err("missing linker script path".into());
                }
                a.link.scripts.push(path.into());
            }
            "--gc-sections" => a.link.gc_sections = true,
            "-e" | "--entry" => a.link.entry = Some(next(&mut i, arg)?),
            "-l" => a.link.libraries.push(next(&mut i, "-l")?),
            "-L" if linking => a.link.search_paths.push(PathBuf::from(next(&mut i, "-L")?)),
            "-L" | "--keep-locals" => {
                elf_symbols = true;
                edit(&mut a.options, |o| o.with_keep_locals(true));
            }
            "--strip-local-absolute" => {
                elf_symbols = true;
                edit(&mut a.options, |o| o.with_strip_local_absolute(true));
            }
            "--elf-stt-common=yes" | "--elf-stt-common=no" => {
                elf_symbols = true;
                edit(&mut a.options, |o| {
                    o.with_elf_stt_common(arg.ends_with("=yes"))
                });
            }
            "--dynamic-linker" => {
                a.link.dynamic_linker = Some(PathBuf::from(next(&mut i, arg)?));
            }
            "-shared" => a.link.shared = true,
            "-bundle" => a.link.bundle = true,
            "-pie" => a.link.pie = true,
            // GNU as's spelling, which is the one build systems pass, with
            // the long form the other options here have.
            _ if arg.starts_with("-mimplicit-it=") || arg.starts_with("--mimplicit-it=") => {
                let v = arg.split_once('=').map(|(_, v)| v).unwrap_or_default();
                let mode = ImplicitIt::from_name(v).ok_or_else(|| {
                    format!("unknown implicit IT mode `{v}`; expected never, arm, thumb or always")
                })?;
                edit(&mut a.options, |o| o.with_implicit_it(mode));
            }
            _ if arg.starts_with("-l") && arg.len() > 2 => {
                a.link.libraries.push(arg[2..].to_string());
            }
            _ if arg.starts_with("-L") && arg.len() > 2 => {
                a.link.search_paths.push(PathBuf::from(&arg[2..]));
            }
            _ if arg.starts_with("-I") && arg.len() > 2 => {
                let dir = PathBuf::from(&arg[2..]);
                edit(&mut a.options, |o| o.with_include_path(dir));
            }
            _ if arg.starts_with('-') && arg.len() > 1 => {
                return Err(format!("unknown option `{arg}`"));
            }
            _ => a.inputs.push(PathBuf::from(arg)),
        }
        i += 1;
    }

    if a.inputs.is_empty() {
        // GCC -pipe omits the source path entirely.
        a.inputs.push(PathBuf::from("-"));
    }
    if a.inputs
        .iter()
        .filter(|p| p.as_path() == Path::new("-"))
        .nth(1)
        .is_some()
    {
        return Err("standard input can only be read once".into());
    }
    // A target triple names the architecture first and the object format
    // with the rest of it: `arm64-apple-macos` is arm64 in a Mach-O object,
    // `x86_64-pc-windows-msvc` x86-64 in a COFF one.
    if let Some(name) = a.arch.clone()
        && arch::lookup(&name).is_none()
        // Architecture names themselves can contain hyphens (x86-64,
        // armv7-a). Match the longest supported name first.
        && let Some((split, _)) = name.rmatch_indices('-')
            .find(|(i, _)| arch::lookup(&name[..*i]).is_some())
    {
        if !a.format_given {
            a.format = Format::for_target(&name[split + 1..]);
        }
        if name.starts_with("mips") && name.ends_with("abin32") {
            mips_abi.get_or_insert("mipsn32");
        }
        a.arch = Some(
            if name.ends_with("gnux32")
                && arch::lookup(&name[..split]).is_some_and(|target| target.name() == "x86-64")
            {
                "x32".into()
            } else {
                name[..split].to_string()
            },
        );
        // A Darwin triple says which macOS the object is for, which decides
        // its version load command and whether the linker is given a
        // compact unwind table; see `rsasm::output::macho`.
        edit(&mut a.options, |o| o.with_target_triple(name));
    }
    if elfx32 {
        if x86_mode.is_some_and(|mode| mode != "x32") {
            return Err("elfx32 requires the x32 ABI".into());
        }
        x86_mode = Some("x32");
    }
    if let Some(mode) = x86_mode {
        if let Some(name) = &a.arch {
            let selected = arch::lookup(name).map(|target| target.name());
            if mode == "x32" && selected == Some("x86-64") {
                a.arch = Some(mode.into());
            } else if selected != Some(mode) {
                return Err(format!(
                    "requested {mode} mode is incompatible with `{name}`"
                ));
            }
        } else {
            a.arch = Some(mode.into());
        }
    }
    // The ABI selects the pointer width, register names, ELF class and
    // relocation format together. Retain the target's byte order.
    if kpic || mips_abi.is_some() {
        let target = a
            .arch
            .as_deref()
            .map_or_else(arch::default_arch, arch::lookup)
            .ok_or("unknown architecture for ABI or -KPIC")?;
        if let Some(abi) = mips_abi {
            if target.elf_machine() != 8 {
                return Err("the selected ABI requires a MIPS target".into());
            }
            let suffix = if target.endian() == arch::Endian::Little {
                "el"
            } else {
                ""
            };
            a.arch = Some(format!("{abi}{suffix}"));
        } else if !matches!(target.elf_machine(), 2 | 8 | 43) {
            return Err("-KPIC requires a MIPS or SPARC target".into());
        }
    }
    if let Some(base) = base {
        if !a.format.is_flat() || a.link.wanted {
            return Err("`--base` requires `-f bin` or `-f ihex` without `--link`".into());
        }
        edit(&mut a.options, |o| o.with_base_addr(base));
    }
    #[cfg(not(feature = "link"))]
    if a.link.wanted {
        return Err(
            "`--link` needs the `link` cargo feature, which this build of rsasm was made without"
                .into(),
        );
    }
    if !a.link.wanted
        && (a.link.image.is_some()
            || !a.link.scripts.is_empty()
            || a.link.gc_sections
            || a.link.entry.is_some()
            || !a.link.libraries.is_empty()
            || !a.link.search_paths.is_empty()
            || a.link.dynamic_linker.is_some()
            || a.link.shared
            || a.link.bundle
            || a.link.pie)
    {
        return Err("linker options require `--link`".into());
    }
    if let Some(image) = format_image {
        if a.link.wanted {
            if a.link.image.is_some_and(|other| image != other) {
                return Err("`-f` and `--oformat` name different load images".into());
            }
            // Keep relocations until qld has applied the linker script
            // and resolved library symbols. Plain -f bin/ihex stays flat.
            a.format = Format::Elf;
            a.link.image = Some(image);
        } else if !a.format.is_flat() {
            return Err("S-record and Amiga Hunk output require `--link`".into());
        }
    }
    if obj_alias && a.options.dialect() == Dialect::Nasm {
        a.format = Format::Omf;
    }
    if (!a.link.scripts.is_empty() || a.link.image.is_some()) && a.format != Format::Elf {
        return Err("`-T` and `--oformat` require ELF input".into());
    }
    if a.link.image.is_some()
        && (a.link.shared || a.link.pie || a.link.bundle || a.link.dynamic_linker.is_some())
    {
        return Err("firmware and Hunk images require a static ELF link".into());
    }
    if a.link.image == Some(LinkImage::AmigaHunk) && a.arch.is_none() {
        a.arch = Some("m68k".into());
    }
    if elf_symbols && a.format != Format::Elf {
        return Err("ELF symbol options require ELF output".into());
    }
    if a.options.coff_bigobj() && a.format != Format::Coff {
        return Err("`-mbig-obj` requires COFF output".into());
    }
    if let Some(exec) = execstack {
        if a.format != Format::Elf {
            return Err("`--noexecstack` and `--execstack` require ELF output".into());
        }
        edit(&mut a.options, |o| o.with_executable_stack(exec));
    }
    if (a.link.shared && a.link.pie) || (a.link.bundle && (a.link.shared || a.link.pie)) {
        return Err("choose only one of `-shared`, `-bundle` and `-pie`".into());
    }
    if a.link.bundle && a.format != Format::MachO {
        return Err("`-bundle` requires Mach-O output".into());
    }
    if a.link.dynamic_linker.is_some() && a.format != Format::Elf {
        return Err("`--dynamic-linker` requires ELF output".into());
    }
    Ok(Some(a))
}

fn parse_int(s: &str) -> Option<u64> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

fn run(args: Args) -> Result<ExitCode, String> {
    let arch = match &args.arch {
        Some(name) => arch::lookup(name).ok_or_else(|| {
            format!(
                "unknown architecture `{name}`; this build supports: {}",
                arch::available().join(", ")
            )
        })?,
        // NASM's defaults: a flat binary starts in 16-bit mode. And an ELF
        // class, however the source is written, names the x86 machine.
        None => match (args.options.dialect(), args.format, args.format_bits) {
            (Dialect::Nasm, Format::Binary | Format::IntelHex, _) => arch::lookup("i8086"),
            (Dialect::Macro11, _, _) => arch::lookup("pdp11"),
            (Dialect::AvrAsm2, _, _) => arch::lookup("avr"),
            // `-f elf32`, `-f win32` and their 64-bit spellings name the x86
            // machine as well as the format, as they do in NASM.
            (_, Format::Omf, None | Some(16)) => arch::lookup("i8086"),
            (_, Format::Elf | Format::Coff | Format::Omf, Some(32)) => arch::lookup("i386"),
            (_, Format::Elf | Format::Coff, Some(64)) => arch::lookup("x86-64"),
            _ => None,
        }
        .or_else(arch::default_arch)
        .ok_or_else(|| "this build has no architecture backends enabled".to_string())?,
    };

    if let Some(bits) = args.format_bits {
        let width = if args.format == Format::Elf {
            output::elf::class_bytes(&*arch) * 8
        } else {
            arch.pointer_bytes(&arch.initial_state()) * 8
        };
        if width != bits {
            return Err(format!(
                "{} is a {width}-bit target, incompatible with the requested {bits}-bit output",
                arch.name()
            ));
        }
    }

    // Refuse a link rsasm cannot hand to qld before assembling anything, so
    // that the answer does not arrive after the work.
    if args.link.image == Some(LinkImage::AmigaHunk) && arch.elf_machine() != 4 {
        return Err("Amiga Hunk output requires m68k".into());
    }
    if arch.name() == "x32" && args.format != Format::Elf {
        return Err("x32 requires ELF output".into());
    }
    #[cfg(feature = "link")]
    if args.link.wanted
        && (arch.name() == "i8086" || !rsasm::link::supports(args.format, arch.elf_machine()))
    {
        return Err(format!(
            "`--link` does not support {} output for {}",
            format_name(args.format),
            arch.name()
        ));
    }

    // Avoid relocation diagnostics before the output writer has a chance
    // to tell the user which image formats this backend supports.
    if args.format == Format::Elf && arch.elf_machine() == 0 {
        return Err(format!(
            "no ELF machine for `{}`. Use `-f bin`, `-f ihex` or `-f vobj`",
            arch.name()
        ));
    }
    if args.format == Format::Omf && !output::omf::supports(&*arch) {
        return Err("OMF requires an i8086 or i386 target".into());
    }
    if args.format == Format::O65 && !output::o65::supports(&*arch) {
        return Err(format!("no o65 writer for `{}`", arch.name()));
    }
    if args.format == Format::Vobj && !output::vobj::supports(&*arch) {
        return Err(format!("no VOBJ writer for `{}`", arch.name()));
    }

    let mut options = args.options.clone().with_format(args.format);
    // When linking, compress the finished image once, after relocation.
    #[cfg(all(feature = "link", feature = "compression"))]
    if args.link.wanted && args.format == Format::Elf {
        options = options.with_debug_compression(DebugCompression::None);
    }
    if !args.dialect_given {
        options = options.with_dialect(arch.default_dialect());
    }
    let mut asm = Assembler::new(arch, options);

    // `-D` definitions are assembled as `.set` before the real input, so they
    // behave exactly like a definition at the top of the first file.
    if !args.defines.is_empty() {
        let mut src = String::new();
        for (k, v) in &args.defines {
            // NASM's `-D` defines a single-line macro.
            if asm.options.dialect() == Dialect::Nasm {
                src.push_str(&format!("%define {k} {v}\n"));
            } else if asm.options.dialect() == Dialect::AvrAsm2 {
                src.push_str(&format!("#define {k} {v}\n"));
            } else {
                src.push_str(&format!(".set {k}, {v}\n"));
            }
        }
        asm.assemble_prelude("<command line>", &src);
    }

    for input in &args.inputs {
        if input == Path::new("-") {
            asm.assemble_reader("<stdin>", io::stdin().lock())
                .map_err(|e| format!("cannot read standard input: {e}"))?;
        } else if let Err(e) = asm.assemble_path(input) {
            return Err(format!("cannot read `{}`: {e}", input.display()));
        }
    }
    let ok = asm.finish();

    if !args.warnings {
        asm.diags.remove_warnings();
    }
    // GNU .print normally writes to stdout. Reserve that stream for
    // the assembled output when it is part of a pipeline.
    if !asm.print_output().is_empty() {
        let result = if args.hex || args.output == Path::new("-") {
            io::stderr().lock().write_all(asm.print_output())
        } else {
            io::stdout().lock().write_all(asm.print_output())
        };
        result.map_err(|e| format!("cannot write .print output: {e}"))?;
    }
    let rendered = asm.diags.render(&asm.sm, args.color);
    if !rendered.is_empty() {
        eprint!("{rendered}");
    }
    if !ok || asm.diags.has_errors() {
        let n = asm.diags.error_count();
        eprintln!("rsasm: {n} error{}", if n == 1 { "" } else { "s" });
        return Ok(ExitCode::FAILURE);
    }
    if args.fatal_warnings
        && asm
            .diags
            .iter()
            .any(|d| d.severity == rsasm::diag::Severity::Warning)
    {
        return Err("warnings treated as errors".into());
    }

    #[cfg(feature = "link")]
    if args.link.wanted && args.format == Format::Elf {
        prepare_elf_for_qld(&mut asm);
    }

    #[allow(unused_mut)]
    let mut bytes = match args.format {
        Format::Elf => output::elf::build(&asm).map_err(|e| e.to_string())?,
        Format::Coff => output::coff::build(&asm).map_err(|e| e.to_string())?,
        Format::MachO => output::macho::build(&asm).map_err(|e| e.to_string())?,
        Format::Omf => output::omf::build(&asm).map_err(|e| e.to_string())?,
        Format::O65 => output::o65::build(&asm).map_err(|e| e.to_string())?,
        Format::Vobj => output::vobj::build(&asm).map_err(|e| e.to_string())?,
        Format::Binary => output::raw::build(&asm).map_err(|e| e.to_string())?,
        Format::IntelHex => output::ihex::build(&asm).map_err(|e| e.to_string())?,
        // `Format` is `#[non_exhaustive]`, so a writer this build does not
        // know about needs an arm; `--format` cannot name one.
        _ => return Err(format!("no writer for {:?} output", args.format)),
    };

    // The object goes straight into the linker, so nothing is written
    // between the two steps; what `-o` names is the program.
    #[cfg(feature = "link")]
    if args.link.wanted {
        bytes = link_image(&args, &asm, bytes)?;
    }

    if args.hex || args.output == Path::new("-") {
        let mut out = io::BufWriter::new(io::stdout().lock());
        let records = args.format == Format::IntelHex
            || matches!(
                args.link.image,
                Some(LinkImage::IntelHex | LinkImage::SRecord)
            );
        let result = if !args.hex || records {
            out.write_all(&bytes)
        } else {
            hex_dump(&mut out, &bytes)
        };
        result
            .and_then(|_| out.flush())
            .map_err(|e| format!("cannot write stdout: {e}"))?;
        return Ok(ExitCode::SUCCESS);
    }

    std::fs::write(&args.output, &bytes)
        .map_err(|e| format!("cannot write `{}`: {e}", args.output.display()))?;
    // Fullrust exposes Unix file permissions without setting cfg(unix).
    #[cfg(all(feature = "link", any(unix, target_os = "fullrust")))]
    if args.link.wanted && args.link.image.is_none()
        // A script can select a firmware format with OUTPUT_FORMAT.
        && (args.format != Format::Elf || bytes.starts_with(b"\x7fELF"))
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&args.output, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("cannot make `{}` executable: {e}", args.output.display()))?;
    }
    Ok(ExitCode::SUCCESS)
}

fn hex_dump(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut line = [b' '; 3 * 16];
    for chunk in bytes.chunks(16) {
        for (&byte, field) in chunk.iter().zip(line.as_chunks_mut::<3>().0) {
            field[0] = DIGITS[usize::from(byte >> 4)];
            field[1] = DIGITS[usize::from(byte & 15)];
        }
        let n = 3 * chunk.len();
        line[n - 1] = b'\n';
        out.write_all(&line[..n])?;
    }
    Ok(())
}

/// The `-f` name of a format, for a diagnostic to quote.
#[cfg(feature = "link")]
fn format_name(format: Format) -> &'static str {
    match format {
        Format::Elf => "elf",
        Format::Coff => "coff",
        Format::MachO => "macho",
        Format::Omf => "omf",
        Format::O65 => "o65",
        Format::Vobj => "vobj",
        Format::Binary => "bin",
        Format::IntelHex => "ihex",
        _ => "this",
    }
}

/// qld 0.2.1 lacks APX GOT relaxation. Give only its in-memory input the
/// ordinary GOTPCREL form, which computes the same displacement. qld can
/// still replace a MOV with LEA by changing just the opcode, preserving
/// both REX2 and extended EVEX register bits. TLS rewrites require prefix
/// support, so leave those relocations for qld to diagnose.
#[cfg(feature = "link")]
fn prepare_elf_for_qld(asm: &mut Assembler) {
    use qld::elf::read::consts::{
        EM_X86_64,
        x86_64::{R_X86_64_CODE_4_GOTPCRELX, R_X86_64_CODE_6_GOTPCRELX, R_X86_64_GOTPCREL},
    };

    if asm.target().elf_machine() == EM_X86_64 {
        for reloc in &mut asm.relocs {
            if matches!(
                reloc.kind,
                R_X86_64_CODE_4_GOTPCRELX | R_X86_64_CODE_6_GOTPCRELX
            ) {
                reloc.kind = R_X86_64_GOTPCREL;
            }
        }
    }
}

/// Links the assembled object into a program and returns its bytes.
///
/// Whatever qld reports along the way is rendered here, in rsasm's own
/// style, before the failure is handed back; a link that fails is an
/// ordinary error with a non-zero exit, as a refused instruction is.
#[cfg(feature = "link")]
fn link_image(args: &Args, asm: &Assembler, object: Vec<u8>) -> Result<Vec<u8>, String> {
    use rsasm::diag::DiagBag;
    use rsasm::link::{self, Kind};

    let kind = if args.link.bundle {
        Kind::Bundle
    } else if args.link.shared {
        Kind::Shared
    } else if args.link.pie {
        Kind::Pie
    } else if args.link.dynamic_linker.is_some() {
        Kind::Executable
    } else {
        Kind::StaticExecutable
    };
    let mut options = link::Options::new()
        .with_kind(kind)
        .with_gc_sections(args.link.gc_sections)
        .with_target(args.format, asm.target().elf_machine());
    #[cfg(feature = "compression")]
    {
        options = options.with_debug_compression(args.options.debug_compression());
    }
    if args.output != Path::new("-") {
        options = options.with_output_name(&args.output);
    }
    if let Some(image) = args.link.image {
        options = options.with_image(image);
    }
    for script in &args.link.scripts {
        options = options.with_script(script);
    }
    if let Some(entry) = &args.link.entry {
        options = options.with_entry(entry);
    }
    if let Some(path) = &args.link.dynamic_linker {
        options = options.with_dynamic_linker(path);
    }
    for dir in &args.link.search_paths {
        options = options.with_search_path(dir);
    }
    for library in &args.link.libraries {
        options = options.with_library(library);
    }

    // The object exists only in memory, so it is named after the first
    // source: that is the file it would otherwise have been written to, and
    // the name a diagnostic about it should use.
    let name = args.inputs.first().and_then(|p| p.file_stem()).map_or_else(
        || "a.o".to_string(),
        |s| format!("{}.o", s.to_string_lossy()),
    );

    let mut diags = DiagBag::new();
    let image = link::link(vec![(name, object)], &options, &mut diags);
    let rendered = diags.render(asm.source_map(), args.color);
    if !rendered.is_empty() {
        eprint!("{rendered}");
    }
    image.map_err(|e| format!("link failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_dump_separates_full_and_partial_lines_without_trailing_spaces() {
        let mut out = Vec::new();
        hex_dump(&mut out, &[]).unwrap();
        assert!(out.is_empty());
        let bytes: Vec<u8> = (0..=255).chain([0xff, 0x0a]).collect();
        hex_dump(&mut out, &bytes).unwrap();
        let lines = std::str::from_utf8(&out)
            .unwrap()
            .split_terminator('\n')
            .collect::<Vec<_>>();
        assert_eq!(lines.len(), 17);
        assert_eq!(lines[0], "00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f");
        assert_eq!(lines[15], "f0 f1 f2 f3 f4 f5 f6 f7 f8 f9 fa fb fc fd fe ff");
        assert_eq!(lines[16], "ff 0a");
        assert!(out.ends_with(b"\n"));
        assert!(hex_dump(&mut &mut [0u8; 2][..], &[1]).is_err());
    }

    #[cfg(feature = "mips")]
    #[test]
    fn mips_abi_selection_preserves_byte_order_and_overrides_the_triple() {
        for (triple, flag, expected) in [
            ("mips64el-unknown-linux-gnuabin32", None, "mipsn32el"),
            ("mips64-unknown-linux-gnuabin32", Some("-64"), "mips64"),
            ("mips64el", Some("-mabi=32"), "mipsel"),
            ("mips", Some("-mabi=n32"), "mipsn32"),
            ("mipsn32el", Some("-mabi=n64"), "mips64el"),
        ] {
            let args = flag
                .into_iter()
                .chain(["-a", triple, "file.s"])
                .map(String::from)
                .collect::<Vec<_>>();
            let parsed = parse_args(&args).unwrap().unwrap();
            assert_eq!(parsed.arch.as_deref(), Some(expected));
        }
    }
}
