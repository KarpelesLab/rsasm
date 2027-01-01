/* Two disjoint ROM ranges. Use a non-default entry for the start records. */
ENTRY(reset)
SECTIONS {
  .text 0x8000 : { *(.text) }
  .data 0x8010 : { *(.data) }
}
