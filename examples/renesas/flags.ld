SECTIONS
{
    .text 0x100 : { *(.text) }
    .sbss_bit 0xffe20 (NOLOAD) : { *(.sbss_bit) }
    ASSERT(SIZEOF(.sbss_bit) <= 0x100, "flags exceed saddr")
}
