SECTIONS
{
  .text 0x100 : { *(.text) }
  TBL 0x12344 : { KEEP(*(TBL)) }
  __start_TBL = ADDR(TBL);
  __size_TBL = SIZEOF(TBL);
  __stop_TBL = ADDR(TBL) + SIZEOF(TBL);
}
