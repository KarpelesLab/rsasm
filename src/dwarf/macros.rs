//! DWARF 5 section 6.3. A macro unit describes the definitions and removals
//! visible at each point in the input, including the nesting of includes.

use super::emit::Blob;
use super::{Flavor, Pos};
use crate::assembler::Assembler;
use crate::section::SectionFlags;
use crate::source::{FileId, Span};
use std::collections::HashMap;

const DW_MACRO_DEFINE: u8 = 1;
const DW_MACRO_UNDEF: u8 = 2;
const DW_MACRO_START_FILE: u8 = 3;
const DW_MACRO_END_FILE: u8 = 4;

pub(super) enum Event {
    Define(u32, String, String),
    Undef(u32, String),
    Include(u32, FileId),
    EndFile,
}

impl Assembler {
    fn macro_line(&self, span: Span) -> u32 {
        self.source_line(span, self.dwarf_target().flavor)
            .map_or(0, |(_, line)| line)
    }

    pub(crate) fn dwarf_macro_define(&mut self, span: Span, name: &str, params: &str, body: &str) {
        if self.options.debug_macro && self.dwarf.line.source.on {
            let params = params.trim();
            let mut text = if params.is_empty() {
                String::new()
            } else {
                format!("({params})")
            };
            text.push(' ');
            text.push_str(body.trim());
            let line = self.macro_line(span);
            self.dwarf
                .macros
                .push(Event::Define(line, name.into(), text));
        }
    }

    pub(crate) fn dwarf_macro_undef(&mut self, span: Span, name: String) {
        if self.options.debug_macro && self.dwarf.line.source.on {
            let line = self.macro_line(span);
            self.dwarf.macros.push(Event::Undef(line, name));
        }
    }

    pub(crate) fn dwarf_macro_include(&mut self, file: FileId, site: Span) {
        if self.options.debug_macro && self.dwarf.line.source.on {
            let line = self.macro_line(site);
            self.dwarf.macros.push(Event::Include(line, file));
        }
    }

    pub(crate) fn dwarf_macro_end_file(&mut self) {
        if self.options.debug_macro && self.dwarf.line.source.on {
            self.dwarf.macros.push(Event::EndFile);
        }
    }

    /// Includes that contain only macro definitions still need file numbers
    /// even when none of the line table's rows refer to them.
    fn macro_file_number(&mut self, path: &str, file: FileId, pwd: &str) -> u32 {
        match self.dwarf_target().flavor {
            Flavor::Gnu => self.dwarf.line.gnu.allocate_generated(path, pwd),
            Flavor::Llvm => {
                let files = &mut self.dwarf.line.llvm;
                let next = files.files.last_key_value().map_or(1, |(&n, _)| n + 1);
                let md5 = super::md5::md5(self.sm.file(file).src.as_bytes());
                files
                    .try_get_file(None, path, next, Some(md5), true)
                    .expect("the next file number is free")
            }
        }
    }

    /// Emit the macro unit before the line table, so all included paths
    /// are in the table. Its section offset becomes the CU's DW_AT_macros.
    pub(super) fn emit_debug_macro(&mut self) -> Option<Pos> {
        if !self.dwarf.line.source.on || self.dwarf.macros.is_empty() {
            return None;
        }
        let mut b = Blob::new(self.target().endian());
        b.int(5, 2);
        b.u8(2 | u8::from(self.options.dwarf64)); // debug_line_offset, offset_size
        self.line_table_offset(&mut b);
        b.u8(DW_MACRO_START_FILE);
        b.uleb(0); // main file
        b.uleb(0);
        let mut paths = HashMap::new();
        let mut defined = HashMap::new();
        let pwd = super::line::current_dir();
        for event in std::mem::take(&mut self.dwarf.macros) {
            match event {
                Event::Define(line, name, text) => {
                    b.u8(DW_MACRO_DEFINE);
                    b.uleb(line as u64);
                    b.bytes.extend_from_slice(name.as_bytes());
                    b.str(&text.replace('\0', "\\0"));
                    defined.insert(name.to_ascii_lowercase(), name);
                }
                Event::Undef(line, name) => {
                    b.u8(DW_MACRO_UNDEF);
                    b.uleb(line as u64);
                    // Lookup is case-insensitive. Keep the spelling of the
                    // definition in both records.
                    b.str(&defined.remove(&name).unwrap_or(name));
                }
                Event::Include(line, file) => {
                    let path = self.sm.file(file).name.to_string_lossy().into_owned();
                    let num = paths
                        .entry(path)
                        .or_insert_with_key(|path| self.macro_file_number(path, file, &pwd));
                    b.u8(DW_MACRO_START_FILE);
                    b.uleb(line as u64);
                    b.uleb(*num as u64);
                }
                Event::EndFile => b.u8(DW_MACRO_END_FILE),
            }
        }
        b.u8(DW_MACRO_END_FILE);
        b.u8(0);
        let section = self.dwarf_section(".debug_macro", SectionFlags::default(), 0, 1);
        Some(self.push_blob(section, b, Span::DUMMY))
    }
}
