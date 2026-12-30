start:
  mov #0x1234,r0
  mov @#0x1234,r0
  mov (r1)+,-(sp)
  mov @(r1)+,@-(sp)
  mov 4(r3),@6(r4)
  xor r2,r3
  fadd r2
  fsub r2
  fmul r2
  fdiv r2
  sob r3,start
  rts pc
