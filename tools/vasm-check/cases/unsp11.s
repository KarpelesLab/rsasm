  ld r2,#0x1234
  mul.us r1,r2
  mac r1,r2,3
  add r1,r2,(0x1234)
  add (0x1234),r1,r2
  add r1,r2 asr 4
  ld pc,#1
