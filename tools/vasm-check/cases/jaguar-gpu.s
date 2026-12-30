start:
  movei #0x12345678,r1
  add r1,r2
  shlq #1,r2
  addq #32,r2
  move pc,r5
  jr nz,start
  nop
  jump eq,(r7)
  nop
  loadp (r4),r3
  storep r3,(r4)
  pack r1
  unpack r2
  sat24 r3
